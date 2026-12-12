//! Endpoint-bound control work only. Audio reads precomputed updates; it does
//! not touch property stores, worker handles, timers, COM or the worker list.
use super::*;
use std::{
    os::windows::io::AsRawHandle,
    sync::Mutex,
    thread::{self, JoinHandle},
    time::Duration,
};
use windows::Win32::{
    Media::Audio::{DEVICE_STATE_ACTIVE, IMMDevice, IMMDeviceCollection},
    System::Threading::WaitForSingleObject,
};

const PERIOD: Duration = Duration::from_millis(125);
const MAX_READERS: usize = 8;
static READERS: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

// The live-reader and aggregation tests observe the same module unload state.
#[cfg(all(test, feature = "direct-registration"))]
pub(super) static MODULE_TEST: Mutex<()> = Mutex::new(());

// A stopped reader may still be returning from COM. Never wait indefinitely on
// teardown, and prevent COM unloading the module until the OS thread has exited.
fn reap(readers: &mut Vec<JoinHandle<()>>) {
    readers
        .retain(|t| unsafe { WaitForSingleObject(HANDLE(t.as_raw_handle()), 0) != WAIT_OBJECT_0 });
}
pub(super) fn idle() -> bool {
    let Ok(mut readers) = READERS.try_lock() else {
        return false;
    };
    reap(&mut readers);
    readers.is_empty()
}

#[cfg(feature = "direct-registration")]
#[path = "direct.rs"]
mod direct;
#[cfg(feature = "direct-registration")]
use direct::Source;

#[cfg(not(feature = "direct-registration"))]
#[derive(Clone)]
enum Source {
    Device(AgileReference<IMMDevice>),
    // A host without a device collection supplied the complete property store.
    // Never use that store's identity to reopen an actual system endpoint.
    Store(AgileReference<IPropertyStore>),
}
#[cfg(not(feature = "direct-registration"))]
impl Source {
    fn read(&self, expected: &Identity) -> Observation {
        let result = (|| -> Result<Observation> {
            let store = match self {
                Self::Device(reference) => {
                    let d = reference.resolve()?;
                    if unsafe { d.GetState() }? != DEVICE_STATE_ACTIVE
                        || device_id(&d)? != expected.instance
                    {
                        return Ok(Observation::Gone);
                    }
                    unsafe { d.OpenPropertyStore(STGM_READ) }?
                }
                Self::Store(reference) => reference.resolve()?,
            };
            if identity(&store)? != *expected {
                return Ok(Observation::Gone);
            }
            Ok(Observation::read(&store))
        })();
        result.unwrap_or(Observation::Unreadable)
    }
}
#[derive(Clone, PartialEq)]
struct Identity {
    instance: String,
    parent: String,
}
fn device_id(device: &IMMDevice) -> Result<String> {
    unsafe {
        let ptr = device.GetId()?;
        let result = ptr.to_string();
        CoTaskMemFree(Some(ptr.0.cast()));
        Ok(format!(r"SWD\MMDEVAPI\{}", result?.to_ascii_uppercase()))
    }
}
fn identity(store: &IPropertyStore) -> Result<Identity> {
    let instance = property(store, &ENDPOINT_INSTANCE)?.to_ascii_uppercase();
    let parent = property(store, &USB_PARENT)?.to_ascii_uppercase();
    let mut parts = parent.split('\\');
    if !instance.starts_with(r"SWD\MMDEVAPI\{0.0.0.00000000}.{")
        || !instance.ends_with('}')
        || parts.next() != Some("{1}.USB")
        || parts.next() != Some("VID_046D&PID_0B39&MI_00")
        || parts.next().is_none_or(str::is_empty)
        || parts.next().is_some()
    {
        return Err(E_ACCESSDENIED.into());
    }
    Ok(Identity { instance, parent })
}

#[derive(Clone, PartialEq)]
enum Observation {
    Stored(Option<String>),
    Unreadable,
    Gone,
}
impl Observation {
    #[cfg(not(feature = "direct-registration"))]
    fn read(store: &IPropertyStore) -> Self {
        saved_json(store)
            .map(Self::Stored)
            .unwrap_or(Self::Unreadable)
    }
    fn build(&self, format: Format) -> Result<Processor> {
        let data = match self {
            // The standalone effect has no implicit EQ. Reuse the existing
            // no-band, zero-preamp passthrough if no profile has been written.
            #[cfg(feature = "direct-registration")]
            Self::Stored(None) => Err(()),
            Self::Stored(value) => Ok(value.as_deref()),
            _ => Err(()),
        };
        let settings = Settings::for_endpoint(data, || format.legacy_bypass);
        let plan = settings
            .plan(format.rate)
            .map_err(|_| APOERR_INVALID_COEFFICIENT)?;
        let mut dsp = Processor::new(plan, format.channels as usize)
            .map_err(|_| APOERR_INVALID_CONNECTION_FORMAT)?;
        dsp.set_bypass(settings.bypass);
        Ok(dsp)
    }
}

#[derive(Clone, Copy)]
struct Format {
    rate: u32,
    channels: u32,
    legacy_bypass: bool,
}

pub(super) struct Binding {
    source: Option<Source>,
    initial: Observation,
    identity: Identity,
    legacy_bypass: bool,
}
impl Binding {
    pub(super) fn capture(
        provided: Option<&IPropertyStore>,
        _legacy: Option<&IPropertyStore>,
        collection: Option<&IMMDeviceCollection>,
        discovery: bool,
    ) -> Result<Self> {
        let (store, source) = if let Some(devices) = collection {
            // APOInitSystemEffects2/3: only the last collection item is the endpoint.
            let index = unsafe { devices.GetCount() }?
                .checked_sub(1)
                .ok_or(E_ACCESSDENIED)?;
            let device = unsafe { devices.Item(index) }?;
            let store = unsafe { device.OpenPropertyStore(STGM_READ) }?;
            let bound = identity(&store)?;
            if device_id(&device)? != bound.instance {
                return Err(E_ACCESSDENIED.into());
            }
            // Some hosts omit the older store. Never accept conflicting IDs.
            if let Some(s) = provided
                && let Ok(v) = property(s, &ENDPOINT_INSTANCE)
                && !v.is_empty()
                && !v.eq_ignore_ascii_case(&bound.instance)
            {
                return Err(E_ACCESSDENIED.into());
            }
            #[cfg(feature = "direct-registration")]
            let source = (!discovery
                && unsafe { device.GetState() }.ok() == Some(DEVICE_STATE_ACTIVE))
            .then_some(Source::Machine);
            #[cfg(not(feature = "direct-registration"))]
            let source = if discovery {
                None
            } else {
                AgileReference::new(&device).ok().map(Source::Device)
            };
            (store, source)
        } else {
            let store = provided.ok_or(E_POINTER)?.clone();
            #[cfg(feature = "direct-registration")]
            let source = (!discovery).then_some(Source::Machine);
            #[cfg(not(feature = "direct-registration"))]
            let source = if discovery {
                None
            } else {
                AgileReference::new(&store).ok().map(Source::Store)
            };
            (store, source)
        };
        let identity = identity(&store)?;
        Ok(Self {
            source,
            #[cfg(feature = "direct-registration")]
            initial: Observation::Stored(None),
            #[cfg(not(feature = "direct-registration"))]
            initial: Observation::read(&store),
            identity,
            #[cfg(feature = "direct-registration")]
            legacy_bypass: false,
            #[cfg(not(feature = "direct-registration"))]
            legacy_bypass: legacy_bypass(_legacy),
        })
    }

    pub(super) fn prepare(
        &self,
        rate: u32,
        channels: u32,
        max_frames: u32,
    ) -> Result<LockedStream> {
        let format = Format {
            rate,
            channels,
            legacy_bypass: self.legacy_bypass,
        };
        let initial = self
            .source
            .as_ref()
            .map(|s| s.read(&self.identity))
            .unwrap_or_else(|| self.initial.clone());
        let mut stream = LockedStream::new(Stream {
            dsp: LiveProcessor::new(initial.build(format)?),
            channels,
            max_frames,
        })?;
        if let Some(source) = &self.source
            && initial != Observation::Gone
        {
            stream.reader = start(
                source.clone(),
                self.identity.clone(),
                initial,
                format,
                stream.shared.clone(),
            );
        }
        Ok(stream)
    }
}

fn start(
    source: Source,
    expected: Identity,
    mut previous: Observation,
    format: Format,
    shared: Arc<Locked<Shared>>,
) -> Option<thread::Thread> {
    let mut readers = READERS.try_lock().ok()?;
    reap(&mut readers);
    if readers.len() >= MAX_READERS {
        return None;
    }
    let task = thread::Builder::new()
        .name("G321 EQ".into())
        .spawn(move || {
            #[cfg(not(feature = "direct-registration"))]
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return;
            }
            let control = shared.get();
            while !control.stop.load(Ordering::Acquire) {
                thread::park_timeout(PERIOD);
                if control.stop.load(Ordering::Acquire) {
                    break;
                }
                // No store polling while stopped, idle or before the first block.
                if !control.activity.swap(false, Ordering::AcqRel) {
                    continue;
                }
                let current = source.read(&expected);
                if control.stop.load(Ordering::Acquire) {
                    break;
                }
                if previous == current {
                    continue;
                }
                let Ok(dsp) = current
                    .build(format)
                    .or_else(|_| Observation::Unreadable.build(format))
                else {
                    continue;
                };
                if control.updates.publish(dsp) {
                    if current == Observation::Gone {
                        break;
                    }
                    previous = current;
                }
            }
            #[cfg(not(feature = "direct-registration"))]
            {
                drop(source);
                unsafe { CoUninitialize() };
            }
        })
        .ok()?;
    let thread = task.thread().clone();
    readers.push(task);
    Some(thread)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[cfg(not(feature = "direct-registration"))]
    use windows::Win32::UI::Shell::PropertiesSystem::PSCreateMemoryPropertyStore;

    #[cfg(not(feature = "direct-registration"))]
    fn put(store: &IPropertyStore, key: PROPERTYKEY, text: &str) {
        let mut owned: Vec<_> = text.encode_utf16().chain(Some(0)).collect();
        // SetValue copies the string. This temporary variant only borrows
        // the Vec; its normal Drop would free that buffer with CoTaskMemFree.
        let mut value = std::mem::ManuallyDrop::new(PROPVARIANT::default());
        unsafe {
            let inner = &mut *value.Anonymous.Anonymous;
            inner.vt = VT_LPWSTR;
            inner.Anonymous.pwszVal = PWSTR(owned.as_mut_ptr());
            store.SetValue(&key, &*value).unwrap();
        }
    }

    #[test]
    fn missing_profile_policy_is_specific_to_the_build() {
        let format = Format {
            rate: 48000,
            channels: 2,
            legacy_bypass: false,
        };
        let mut missing = Observation::Stored(None).build(format).unwrap();
        let mut frame = [-0.0_f32, 0.25];
        missing.process(&mut frame).unwrap();
        if cfg!(feature = "direct-registration") {
            assert_eq!(frame.map(f32::to_bits), [-0.0_f32, 0.25].map(f32::to_bits));
            assert_eq!(missing.response_db(250.).unwrap(), 0.);
        } else {
            let legacy = Settings::default().plan(format.rate).unwrap();
            assert_eq!(
                missing.response_db(250.).unwrap(),
                legacy.response_db(250., false).unwrap()
            );
        }
        let json = r#"{"version":1,"bands":[],"preamp":{"Manual":-12},"bypass":false}"#;
        let configured = Observation::Stored(Some(json.into()))
            .build(format)
            .unwrap();
        assert_eq!(configured.response_db(250.).unwrap(), -12.);
        assert_eq!(
            Observation::Unreadable
                .build(format)
                .unwrap()
                .response_db(250.)
                .unwrap(),
            0.
        );
    }

    #[cfg(not(feature = "direct-registration"))]
    #[test]
    fn live_reload_uses_only_the_supplied_memory_store() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        }
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { CoUninitialize() }
            }
        }
        let _apartment = Apartment;
        let store = unsafe {
            let mut ptr = ptr::null_mut();
            PSCreateMemoryPropertyStore(&IPropertyStore::IID, &mut ptr).unwrap();
            IPropertyStore::from_raw(ptr)
        };
        put(
            &store,
            ENDPOINT_INSTANCE,
            r"SWD\MMDEVAPI\{0.0.0.00000000}.{CCE51093-305C-4A65-8FE9-6760301D3414}",
        );
        put(
            &store,
            USB_PARENT,
            r"{1}.USB\VID_046D&PID_0B39&MI_00\private",
        );
        let eq = PROPERTYKEY {
            fmtid: CLSID,
            pid: SETTINGS_PID,
        };
        put(
            &store,
            eq,
            r#"{"version":1,"bands":[],"preamp":{"Manual":-6},"bypass":false}"#,
        );
        let binding = Binding::capture(Some(&store), None, None, false).unwrap();
        assert!(matches!(&binding.source, Some(Source::Store(_))));
        check_live_updates(
            binding,
            |json| put(&store, eq, json),
            || put(&store, USB_PARENT, r"{1}.USB\VID_046D&PID_0B39&MI_00\other"),
        );
    }

    pub(super) fn check_live_updates(
        binding: Binding,
        change: impl Fn(&str),
        retarget: impl FnOnce(),
    ) {
        #[cfg(feature = "direct-registration")]
        let _guard = MODULE_TEST.lock().unwrap();
        let mut stream = binding.prepare(48000, 2, 128).unwrap();
        let mut wait_for = |db: f32| {
            let target = 0.25 * 10f32.powf(db / 20.);
            let start = Instant::now();
            loop {
                let (audio, shared) = stream.parts();
                shared.activity.store(true, Ordering::Release);
                let mut pcm = [0.25; 256];
                audio.dsp.process(&mut pcm, &shared.updates).unwrap();
                assert!(pcm.iter().all(|s| (0.0..=0.25001).contains(s)));
                if pcm.iter().all(|s| (*s - target).abs() < 0.00001) {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(3),
                    "no transition to {db} dB"
                );
                thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for(-6.);
        change(r#"{"version":1,"bands":[],"preamp":{"Manual":-12},"bypass":false}"#);
        wait_for(-12.);
        change("{");
        wait_for(0.);
        change(r#"{"version":1,"bands":[],"preamp":{"Manual":-9},"bypass":false}"#);
        wait_for(-9.);
        retarget();
        wait_for(0.);
        drop(stream);
        let start = Instant::now();
        while !idle() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
    }
}
