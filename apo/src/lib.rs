//! Windows 10 endpoint effect. Only construction/negotiation touches COM properties.
#![allow(non_snake_case)]
use g321_peq::Processor;
use g321_settings::{SETTINGS_PID, Settings};
use std::sync::OnceLock;
use std::{
    cell::UnsafeCell,
    ffi::c_void,
    mem::size_of,
    ptr::{self, NonNull},
    slice,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::*,
        Media::{Audio::Apo::*, Multimedia::KSDATAFORMAT_SUBTYPE_IEEE_FLOAT},
        System::{
            Com::{StructuredStorage::*, *},
            Memory::*,
            Variant::{VT_EMPTY, VT_LPWSTR, VT_UI4},
        },
        UI::Shell::PropertiesSystem::IPropertyStore,
    },
    core::*,
};

pub const CLSID: GUID = GUID::from_u128(0xd22c0b6a_cbaa_4e95_ab97_1132a464b491);
pub const BYPASS: PROPERTYKEY = PROPERTYKEY {
    fmtid: CLSID,
    pid: 2,
};
const USB_PARENT: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
    pid: 2,
};
const ENDPOINT_INSTANCE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0x9c119480_ddc2_4954_a150_5bd240d454ad),
    pid: 2,
};

fn property(store: &IPropertyStore, key: &PROPERTYKEY) -> Result<String> {
    unsafe {
        let mut value = store.GetValue(key)?;
        let string = PropVariantToStringAlloc(&value);
        let cleared = PropVariantClear(&mut value);
        let raw = string?;
        let result = raw.to_string();
        CoTaskMemFree(Some(raw.0.cast()));
        cleared?;
        Ok(result?)
    }
}

// Keep absence (VT_EMPTY) separate from malformed values and failed reads.
// The endpoint writer stores PID 3 as VT_LPWSTR, never a converted variant.
fn saved_json(store: &IPropertyStore) -> Result<Option<String>> {
    unsafe {
        let mut value = store.GetValue(&PROPERTYKEY {
            fmtid: CLSID,
            pid: SETTINGS_PID,
        })?;
        let inner = &*value.Anonymous.Anonymous;
        let result = match inner.vt {
            VT_EMPTY => Ok(None),
            VT_LPWSTR if !inner.Anonymous.pwszVal.is_null() => inner
                .Anonymous
                .pwszVal
                .to_string()
                .map(Some)
                .map_err(Into::into),
            _ => Err(E_INVALIDARG.into()),
        };
        PropVariantClear(&mut value)?;
        result
    }
}

fn legacy_bypass(store: Option<&IPropertyStore>) -> bool {
    let Some(store) = store else { return false };
    unsafe {
        let Ok(mut value) = store.GetValue(&BYPASS) else {
            return true;
        };
        let inner = &*value.Anonymous.Anonymous;
        let bypass = match inner.vt {
            VT_EMPTY => false,
            VT_UI4 => inner.Anonymous.ulVal != 0,
            VT_LPWSTR if !inner.Anonymous.pwszVal.is_null() => {
                !matches!(inner.Anonymous.pwszVal.to_string().as_deref(), Ok("0"))
            }
            _ => true,
        };
        PropVariantClear(&mut value).is_err() || bypass
    }
}

fn target(store: &IPropertyStore) -> Result<bool> {
    let instance = property(store, &ENDPOINT_INSTANCE)?.to_ascii_uppercase();
    let parent = property(store, &USB_PARENT)?.to_ascii_uppercase();
    let mut parts = parent.split('\\');
    Ok(instance.starts_with(r"SWD\MMDEVAPI\{0.0.0.00000000}.{")
        && parts.next() == Some("{1}.USB")
        && parts.next() == Some("VID_046D&PID_0B39&MI_00")
        && parts.next().is_some_and(|s| !s.is_empty())
        && parts.next().is_none())
}

fn format(media: &IAudioMediaType) -> Result<UNCOMPRESSEDAUDIOFORMAT> {
    let mut f = UNCOMPRESSEDAUDIOFORMAT::default();
    unsafe {
        media.GetUncompressedAudioFormat(&mut f)?;
    }
    if f.guidFormatType != KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        || f.dwBytesPerSampleContainer != 4
        || f.dwValidBitsPerSample != 32
        || !(1..=32).contains(&f.dwSamplesPerFrame)
        || !(8000.0..=384000.).contains(&f.fFramesPerSecond)
        || f.fFramesPerSecond.fract() != 0.
    {
        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
    }
    Ok(f)
}
fn negotiate(
    opposite: Ref<IAudioMediaType>,
    request: Ref<IAudioMediaType>,
) -> Result<IAudioMediaType> {
    let requested = request.ok()?;
    let f = format(requested)?;
    if let Some(other) = opposite.as_ref()
        && f != format(other)?
    {
        return Err(APOERR_FORMAT_NOT_SUPPORTED.into());
    }
    Ok(requested.clone())
}

struct Stream {
    dsp: Processor,
    channels: u32,
    max_frames: u32,
}
// All DSP coefficients and delay lines live inside Stream. A dedicated page
// allocation avoids locking (and later unlocking) unrelated heap objects.
// This covers DSP data, not the host buffers, COM wrapper or code pages.
const _: () = assert!(!std::mem::needs_drop::<Stream>());
struct LockedStream(NonNull<Stream>);

impl LockedStream {
    fn new(stream: Stream) -> Result<Self> {
        let bytes = size_of::<Stream>();
        unsafe {
            // VirtualAlloc gives page-aligned storage; Stream uses only
            // naturally aligned scalars and fixed-size arrays.
            let region = VirtualAlloc(None, bytes, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
            let ptr = NonNull::new(region.cast::<Stream>()).ok_or(E_OUTOFMEMORY)?;
            if let Err(e) = VirtualLock(region, bytes) {
                let _ = VirtualFree(region, 0, MEM_RELEASE);
                return Err(e);
            }
            ptr.as_ptr().write(stream);
            Ok(Self(ptr))
        }
    }

    fn get_mut(&mut self) -> &mut Stream {
        // The slot guard serializes all readers/writers and release.
        unsafe { self.0.as_mut() }
    }
}

impl Drop for LockedStream {
    fn drop(&mut self) {
        unsafe {
            let region = self.0.as_ptr().cast();
            ptr::drop_in_place(self.0.as_ptr());
            let _ = VirtualUnlock(region, size_of::<Stream>());
            let _ = VirtualFree(region, 0, MEM_RELEASE);
        }
    }
}

#[derive(Default)]
struct StreamSlot {
    busy: AtomicBool,
    value: UnsafeCell<Option<LockedStream>>,
}
// A successful acquire grants exclusive access until the release store.
// The callback never waits if a host violates the lock/unlock sequencing.
unsafe impl Sync for StreamSlot {}
impl StreamSlot {
    fn access<T>(&self, f: impl FnOnce(&mut Option<LockedStream>) -> Result<T>) -> Result<T> {
        self.try_access(f)
            .unwrap_or_else(|| Err(APOERR_APO_LOCKED.into()))
    }
    // The audio thread must not convert HRESULT into windows::core::Error:
    // that conversion can query COM error information even on contention.
    fn try_access<T>(&self, f: impl FnOnce(&mut Option<LockedStream>) -> T) -> Option<T> {
        if self
            .busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return None;
        }
        struct Guard<'a>(&'a AtomicBool);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _guard = Guard(&self.busy);
        Some(f(unsafe { &mut *self.value.get() }))
    }
}
#[implement(
    IAudioProcessingObject,
    IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectRT,
    IAudioSystemEffects
)]
#[derive(Default)]
struct Effect {
    initialized: AtomicBool,
    bypass: AtomicBool,
    settings: OnceLock<Settings>,
    stream: StreamSlot,
    // Last field: keep the module alive until the locked stream is released.
    _module: ModuleRef,
}
impl IAudioSystemEffects_Impl for Effect_Impl {}
impl IAudioProcessingObject_Impl for Effect_Impl {
    fn Reset(&self) -> Result<()> {
        self.stream.access(|slot| {
            if let Some(stream) = slot.as_mut().map(LockedStream::get_mut) {
                stream.dsp.set_bypass(true);
                stream.dsp.set_bypass(self.bypass.load(Ordering::Relaxed));
            }
            Ok(())
        })
    }
    fn GetLatency(&self) -> Result<i64> {
        Ok(0)
    }
    fn GetRegistrationProperties(&self) -> Result<*mut APO_REG_PROPERTIES> {
        let mut r = APO_REG_PROPERTIES {
            clsid: CLSID,
            Flags: APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0),
            u32MajorVersion: 1,
            u32MinInputConnections: 1,
            u32MaxInputConnections: 1,
            u32MinOutputConnections: 1,
            u32MaxOutputConnections: 1,
            u32MaxInstances: u32::MAX,
            u32NumAPOInterfaces: 1,
            iidAPOInterfaceList: [IAudioProcessingObject::IID],
            ..Default::default()
        };
        for (dst, c) in r
            .szFriendlyName
            .iter_mut()
            .zip("G321 Control PEQ".encode_utf16())
        {
            *dst = c;
        }
        unsafe {
            let p = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()).cast::<APO_REG_PROPERTIES>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(r);
            Ok(p)
        }
    }
    fn Initialize(&self, n: u32, data: *const u8) -> Result<()> {
        if self.initialized.load(Ordering::Acquire) {
            return Err(APOERR_ALREADY_INITIALIZED.into());
        }
        if data.is_null()
            || ![
                size_of::<APOInitSystemEffects>(),
                size_of::<APOInitSystemEffects2>(),
            ]
            .contains(&(n as usize))
        {
            return Err(E_INVALIDARG.into());
        }
        // Both Win10 initialization structures share this prefix.
        let init = unsafe { &*data.cast::<APOInitSystemEffects>() };
        if init.APOInit.cbSize != n || init.APOInit.clsid != CLSID {
            return Err(E_INVALIDARG.into());
        }
        let store = init.pAPOEndpointProperties.as_ref().ok_or(E_POINTER)?;
        if !target(store)? {
            return Err(E_ACCESSDENIED.into());
        }
        let raw = saved_json(store);
        let settings = Settings::for_endpoint(raw.as_ref().map(|s| s.as_deref()), || {
            legacy_bypass(init.pAPOSystemEffectsProperties.as_ref())
        });
        let bypass = settings.bypass;
        self.settings
            .set(settings)
            .map_err(|_| APOERR_ALREADY_INITIALIZED)?;
        self.bypass.store(bypass, Ordering::Relaxed);
        self.initialized.store(true, Ordering::Release);
        Ok(())
    }
    fn IsInputFormatSupported(
        &self,
        o: Ref<IAudioMediaType>,
        r: Ref<IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        negotiate(o, r)
    }
    fn IsOutputFormatSupported(
        &self,
        o: Ref<IAudioMediaType>,
        r: Ref<IAudioMediaType>,
    ) -> Result<IAudioMediaType> {
        negotiate(o, r)
    }
    fn GetInputChannelCount(&self) -> Result<u32> {
        self.stream.access(|slot| {
            slot.as_mut()
                .map(|s| s.get_mut().channels)
                .ok_or_else(|| APOERR_NOT_INITIALIZED.into())
        })
    }
}
impl IAudioProcessingObjectConfiguration_Impl for Effect_Impl {
    fn LockForProcess(
        &self,
        n: u32,
        i: *const *const APO_CONNECTION_DESCRIPTOR,
        m: u32,
        o: *const *const APO_CONNECTION_DESCRIPTOR,
    ) -> Result<()> {
        if !self.initialized.load(Ordering::Acquire) {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        self.stream.access(|slot| {
            if slot.is_some() {
                return Err(APOERR_APO_LOCKED.into());
            }
            if (n, m) != (1, 1) {
                return Err(APOERR_NUM_CONNECTIONS_INVALID.into());
            }
            let (input, output) = unsafe {
                (
                    i.as_ref().and_then(|p| p.as_ref()).ok_or(E_POINTER)?,
                    o.as_ref().and_then(|p| p.as_ref()).ok_or(E_POINTER)?,
                )
            };
            let f = format(input.pFormat.as_ref().ok_or(E_POINTER)?)?;
            if f != format(output.pFormat.as_ref().ok_or(E_POINTER)?)? {
                return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
            }
            if input.u32MaxFrameCount == 0 || output.u32MaxFrameCount < input.u32MaxFrameCount {
                return Err(APOERR_INVALID_OUTPUT_MAXFRAMECOUNT.into());
            }
            let plan = self
                .settings
                .get()
                .ok_or(APOERR_NOT_INITIALIZED)?
                .plan(f.fFramesPerSecond as u32)
                .map_err(|_| APOERR_INVALID_COEFFICIENT)?;
            let mut dsp = Processor::new(plan, f.dwSamplesPerFrame as usize)
                .map_err(|_| APOERR_INVALID_CONNECTION_FORMAT)?;
            dsp.set_bypass(self.bypass.load(Ordering::Relaxed));
            *slot = Some(LockedStream::new(Stream {
                dsp,
                channels: f.dwSamplesPerFrame,
                max_frames: input.u32MaxFrameCount,
            })?);
            Ok(())
        })
    }
    fn UnlockForProcess(&self) -> Result<()> {
        self.stream.access(|slot| {
            slot.take()
                .map(|_| ())
                .ok_or(APOERR_ALREADY_UNLOCKED.into())
        })
    }
}
impl IAudioProcessingObjectRT_Impl for Effect_Impl {
    fn APOProcess(
        &self,
        n: u32,
        i: *const *const APO_CONNECTION_PROPERTY,
        m: u32,
        o: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        if (n, m) != (1, 1) {
            return;
        }
        unsafe {
            let Some(input) = i.as_ref().and_then(|p| p.as_ref()).copied() else {
                return;
            };
            let Some(out) = o.as_mut().and_then(|p| p.as_mut()) else {
                return;
            };
            out.u32BufferFlags = BUFFER_INVALID;
            out.u32ValidFrameCount = 0;
            let _ = self.stream.try_access(|state| {
                let Some(s) = state.as_mut().map(LockedStream::get_mut) else {
                    return;
                };
                if input.u32ValidFrameCount > s.max_frames
                    || ![BUFFER_VALID, BUFFER_SILENT].contains(&input.u32BufferFlags)
                {
                    return;
                }
                let count = input.u32ValidFrameCount as usize * s.channels as usize;
                if count > 0 {
                    if out.pBuffer == 0
                        || (input.u32BufferFlags == BUFFER_VALID && input.pBuffer == 0)
                    {
                        return;
                    }
                    let dst = out.pBuffer as *mut f32;
                    if input.u32BufferFlags == BUFFER_SILENT {
                        ptr::write_bytes(dst, 0, count);
                    } else if input.pBuffer != out.pBuffer {
                        ptr::copy(input.pBuffer as *const f32, dst, count);
                    }
                    let samples = slice::from_raw_parts_mut(dst, count);
                    if s.dsp.process(samples).is_err() {
                        return;
                    }
                    out.u32BufferFlags = if input.u32BufferFlags == BUFFER_SILENT
                        && samples.iter().all(|v| *v == 0.)
                    {
                        BUFFER_SILENT
                    } else {
                        BUFFER_VALID
                    };
                } else {
                    out.u32BufferFlags = input.u32BufferFlags;
                }
                out.u32ValidFrameCount = input.u32ValidFrameCount;
            });
        }
    }
    fn CalcInputFrames(&self, n: u32) -> u32 {
        n
    }
    fn CalcOutputFrames(&self, n: u32) -> u32 {
        n
    }
}

static OBJECTS: AtomicUsize = AtomicUsize::new(0);
static SERVER_LOCKS: AtomicUsize = AtomicUsize::new(0);

struct ModuleRef;
impl Default for ModuleRef {
    fn default() -> Self {
        OBJECTS.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for ModuleRef {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::AcqRel);
    }
}
#[implement(IClassFactory)]
#[derive(Default)]
struct Factory {
    _module: ModuleRef,
}
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> Result<()> {
        if out.is_null() || iid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe {
            *out = ptr::null_mut();
        }
        if outer.as_ref().is_some() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let effect: IAudioProcessingObject = Effect::default().into();
        unsafe { effect.query(iid, out).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            SERVER_LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            SERVER_LOCKS
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
                .map_err(|_| E_UNEXPECTED)?;
        }
        Ok(())
    }
}

/// # Safety
/// COM requires valid GUID inputs and writable output pointer storage.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    class: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || class.is_null() || iid.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = ptr::null_mut();
        if *class != CLSID {
            return CLASS_E_CLASSNOTAVAILABLE;
        }
        let factory: IClassFactory = Factory::default().into();
        factory.query(iid, out)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if OBJECTS.load(Ordering::Acquire) == 0 && SERVER_LOCKS.load(Ordering::Acquire) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_contended_slot_returns_immediately() {
        let slot = StreamSlot::default();
        assert_eq!(
            slot.try_access(|_| slot.try_access(|_| panic!("reentered"))),
            Some(None::<()>)
        );
        assert_eq!(slot.try_access(|s| s.is_none()), Some(true));
    }

    #[test]
    fn locked_dsp_can_be_released_and_recreated_without_an_endpoint() {
        let slot = StreamSlot::default();
        for _ in 0..2 {
            let dsp = Processor::new(Settings::default().plan(48000).unwrap(), 2).unwrap();
            let stream = LockedStream::new(Stream {
                dsp,
                channels: 2,
                max_frames: 1,
            })
            .unwrap();
            slot.access(|s| {
                *s = Some(stream);
                Ok(())
            })
            .unwrap();
            let mut frame = [0.5, 0.];
            slot.try_access(|s| s.as_mut().unwrap().get_mut().dsp.process(&mut frame))
                .unwrap()
                .unwrap();
            assert!(frame[0].is_finite() && frame[0] != 0.);
            assert_eq!(frame[1], 0.);
            slot.access(|s| {
                *s = None;
                Ok(())
            })
            .unwrap();
        }
    }
}
