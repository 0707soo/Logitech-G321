//! Optional COM aggregation. The controller owns one private IUnknown and
//! must keep it alive while it exposes any public interface. No interface
//! from the private, ordinary Effect is ever returned to that controller.
use super::*;
use std::sync::atomic::AtomicU32;

#[repr(C)]
struct Inner {
    unknown: &'static IUnknown_Vtbl,
    refs: AtomicU32,
    apo: Face<IAudioProcessingObject>,
    config: Face<IAudioProcessingObjectConfiguration>,
    rt: Face<IAudioProcessingObjectRT>,
    fx: Face<IAudioSystemEffects>,
}

// Every public interface has this prefix. The outer reference is borrowed:
// AddRef here would create a cycle and prevent normal controller teardown.
#[repr(C)]
struct Header {
    table: *const c_void,
    controller: *mut c_void,
}
#[repr(C)]
struct Face<I> {
    header: Header,
    target: I,
}
impl<I: Interface> Face<I> {
    fn new(table: &'static I::Vtable, outer: &IUnknown, target: I) -> Self {
        Self {
            header: Header {
                table: ptr::from_ref(table).cast(),
                controller: outer.as_raw(),
            },
            target,
        }
    }
}

// SAFETY: as required by COM, the controller outlives the inner object.
pub(super) unsafe fn create(class: GUID, outer: &IUnknown) -> Result<IUnknown> {
    let apo: IAudioProcessingObject = Effect {
        class,
        ..Default::default()
    }
    .into();
    let inner = Box::new(Inner {
        unknown: &PRIVATE,
        refs: AtomicU32::new(1),
        config: Face::new(&CONFIG, outer, apo.cast()?),
        rt: Face::new(&RT, outer, apo.cast()?),
        fx: Face::new(&FX, outer, apo.cast()?),
        apo: Face::new(&APO, outer, apo),
    });
    Ok(unsafe { IUnknown::from_raw(Box::into_raw(inner).cast()) })
}

static PRIVATE: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: inner_query,
    AddRef: inner_add,
    Release: inner_release,
};

unsafe extern "system" fn inner_query(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    unsafe {
        *out = ptr::null_mut();
        let inner = this.cast::<Inner>();
        let public = match *iid {
            IUnknown::IID => {
                inner_add(this);
                *out = this;
                return S_OK;
            }
            IAudioProcessingObject::IID => (&raw mut (*inner).apo).cast(),
            IAudioProcessingObjectConfiguration::IID => (&raw mut (*inner).config).cast(),
            IAudioProcessingObjectRT::IID => (&raw mut (*inner).rt).cast(),
            IAudioSystemEffects::IID => (&raw mut (*inner).fx).cast(),
            _ => return E_NOINTERFACE,
        };
        // The returned public reference belongs to the controlling object.
        outer_add(public);
        *out = public;
        S_OK
    }
}
unsafe extern "system" fn inner_add(this: *mut c_void) -> u32 {
    unsafe { (*this.cast::<Inner>()).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}
unsafe extern "system" fn inner_release(this: *mut c_void) -> u32 {
    let inner = this.cast::<Inner>();
    let remaining = unsafe { (*inner).refs.fetch_sub(1, Ordering::AcqRel) - 1 };
    if remaining == 0 {
        // The final private reference releases all four target interfaces.
        unsafe { drop(Box::from_raw(inner)) };
    }
    remaining
}

// Copy both pointers before invoking the controller. Its Release can destroy
// the whole aggregate, including this header, before the call returns.
unsafe fn controller(this: *mut c_void) -> (*mut c_void, *const IUnknown_Vtbl) {
    let outer = unsafe { (*this.cast::<Header>()).controller };
    (outer, unsafe { *outer.cast::<*const IUnknown_Vtbl>() })
}
const PUBLIC: IUnknown_Vtbl = IUnknown_Vtbl {
    QueryInterface: outer_query,
    AddRef: outer_add,
    Release: outer_release,
};
unsafe extern "system" fn outer_query(
    this: *mut c_void,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let (outer, table) = unsafe { controller(this) };
    unsafe { ((*table).QueryInterface)(outer, iid, out) }
}
unsafe extern "system" fn outer_add(this: *mut c_void) -> u32 {
    let (outer, table) = unsafe { controller(this) };
    unsafe { ((*table).AddRef)(outer) }
}
unsafe extern "system" fn outer_release(this: *mut c_void) -> u32 {
    let (outer, table) = unsafe { controller(this) };
    unsafe { ((*table).Release)(outer) }
}

// Typed ABI trampolines into our existing implementation, not an external
// COM service. All interfaces were obtained at creation; RT neither queries
// the controller nor takes references, allocates, locks or handles settings.
macro_rules! forward {
    ($iface:ty, $method:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty) => {{
        unsafe extern "system" fn call(this: *mut c_void, $($arg: $ty),*) -> $ret {
            let target = unsafe { &(*this.cast::<Face<$iface>>()).target };
            unsafe { (target.vtable().$method)(target.as_raw(), $($arg),*) }
        }
        call
    }};
}
static APO: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
    base__: PUBLIC,
    Reset: forward!(IAudioProcessingObject, Reset() -> HRESULT),
    GetLatency: forward!(IAudioProcessingObject, GetLatency(t: *mut i64) -> HRESULT),
    GetRegistrationProperties: forward!(
        IAudioProcessingObject,
        GetRegistrationProperties(p: *mut *mut APO_REG_PROPERTIES) -> HRESULT
    ),
    Initialize: forward!(
        IAudioProcessingObject,
        Initialize(n: u32, p: *const u8) -> HRESULT
    ),
    IsInputFormatSupported: forward!(
        IAudioProcessingObject,
        IsInputFormatSupported(o: *mut c_void, r: *mut c_void, p: *mut *mut c_void) -> HRESULT
    ),
    IsOutputFormatSupported: forward!(
        IAudioProcessingObject,
        IsOutputFormatSupported(o: *mut c_void, r: *mut c_void, p: *mut *mut c_void) -> HRESULT
    ),
    GetInputChannelCount: forward!(
        IAudioProcessingObject,
        GetInputChannelCount(n: *mut u32) -> HRESULT
    ),
};
static CONFIG: IAudioProcessingObjectConfiguration_Vtbl =
    IAudioProcessingObjectConfiguration_Vtbl {
        base__: PUBLIC,
        LockForProcess: forward!(
            IAudioProcessingObjectConfiguration,
            LockForProcess(
                n: u32,
                i: *const *const APO_CONNECTION_DESCRIPTOR,
                m: u32,
                o: *const *const APO_CONNECTION_DESCRIPTOR,
            ) -> HRESULT
        ),
        UnlockForProcess: forward!(IAudioProcessingObjectConfiguration, UnlockForProcess() -> HRESULT),
    };
static RT: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl {
    base__: PUBLIC,
    APOProcess: forward!(
        IAudioProcessingObjectRT,
        APOProcess(
            n: u32,
            i: *const *const APO_CONNECTION_PROPERTY,
            m: u32,
            o: *mut *mut APO_CONNECTION_PROPERTY,
        ) -> ()
    ),
    CalcInputFrames: forward!(IAudioProcessingObjectRT, CalcInputFrames(n: u32) -> u32),
    CalcOutputFrames: forward!(IAudioProcessingObjectRT, CalcOutputFrames(n: u32) -> u32),
};
static FX: IAudioSystemEffects_Vtbl = IAudioSystemEffects_Vtbl { base__: PUBLIC };

#[cfg(test)]
mod tests {
    use super::*;

    // Simulate a COM host: forward supported public IIDs to the private
    // object, but own the aggregate's identity and entire public lifetime.
    #[repr(C)]
    struct Host {
        table: &'static IUnknown_Vtbl,
        refs: Arc<AtomicU32>,
        private: OnceLock<IUnknown>,
    }
    static HOST: IUnknown_Vtbl = IUnknown_Vtbl {
        QueryInterface: host_query,
        AddRef: host_add,
        Release: host_release,
    };
    unsafe extern "system" fn host_query(
        this: *mut c_void,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        unsafe {
            if *iid == IUnknown::IID {
                host_add(this);
                *out = this;
                return S_OK;
            }
            (*this.cast::<Host>())
                .private
                .get()
                .unwrap()
                .query(iid, out)
        }
    }
    unsafe extern "system" fn host_add(this: *mut c_void) -> u32 {
        let host = unsafe { &*this.cast::<Host>() };
        host.refs.fetch_add(1, Ordering::Relaxed) + 1
    }
    unsafe extern "system" fn host_release(this: *mut c_void) -> u32 {
        let host = this.cast::<Host>();
        let left = {
            let h = unsafe { &*host };
            h.refs.fetch_sub(1, Ordering::AcqRel) - 1
        };
        if left == 0 {
            unsafe { drop(Box::from_raw(host)) };
        }
        left
    }

    fn check_audio(
        private: &IUnknown,
        config: &IAudioProcessingObjectConfiguration,
        rt: &IAudioProcessingObjectRT,
    ) {
        let pcm = [0.25_f32, -0.5, 0.125, -0.25];
        let mut result = [0.875_f32; 4];
        let input = APO_CONNECTION_PROPERTY {
            pBuffer: pcm.as_ptr() as usize,
            u32ValidFrameCount: 2,
            u32BufferFlags: BUFFER_VALID,
            ..Default::default()
        };
        let mut output = APO_CONNECTION_PROPERTY {
            pBuffer: result.as_mut_ptr() as usize,
            ..input
        };
        let run = |out: &mut APO_CONNECTION_PROPERTY| {
            let mut dst = ptr::from_mut(out);
            unsafe { rt.APOProcess(1, &ptr::from_ref(&input), 1, &mut dst) };
        };

        run(&mut output);
        assert_eq!(output.u32BufferFlags, BUFFER_INVALID);
        assert_eq!(output.u32ValidFrameCount, 0);
        assert_eq!(result, [0.875; 4]);

        // Only the test knows the private object layout. Supply a real
        // locked DSP without initializing an endpoint or opening a store.
        let inner = unsafe { &*private.as_raw().cast::<Inner>() };
        let effect = inner.apo.target.cast_object_ref::<Effect>().unwrap();
        let profile =
            Settings::decode(r#"{"version":1,"bands":[],"preamp":{"Manual":-6},"bypass":false}"#)
                .unwrap();
        let dsp = Processor::new(profile.plan(48000).unwrap(), 2).unwrap();
        effect
            .stream
            .access(|slot| {
                *slot = Some(LockedStream::new(Stream {
                    dsp: LiveProcessor::new(dsp),
                    channels: 2,
                    max_frames: 2,
                })?);
                Ok(())
            })
            .unwrap();
        run(&mut output);
        assert_eq!(output.u32BufferFlags, BUFFER_VALID);
        assert_eq!(output.u32ValidFrameCount, 2);
        for (sample, original) in result.into_iter().zip(pcm) {
            assert!((sample - original * 10f32.powf(-6. / 20.)).abs() < 0.00001);
        }
        unsafe { config.UnlockForProcess().unwrap() };
        run(&mut output);
        assert_eq!(output.u32BufferFlags, BUFFER_INVALID);
        assert_eq!(output.u32ValidFrameCount, 0);
    }

    #[test]
    fn controller_owns_public_interfaces_for_both_classes() {
        let _guard = live::MODULE_TEST.lock().unwrap();
        for class in [CLSID, CLSID_WIN11] {
            assert_eq!(DllCanUnloadNow(), S_OK);
            let mut raw = ptr::null_mut();
            unsafe {
                DllGetClassObject(&class, &IClassFactory::IID, &mut raw)
                    .ok()
                    .unwrap()
            };
            let factory = unsafe { IClassFactory::from_raw(raw) };
            let baseline = OBJECTS.load(Ordering::Acquire);
            assert_eq!(baseline, 1);
            let ordinary: IAudioProcessingObject = unsafe { factory.CreateInstance(None).unwrap() };
            let ordinary_rt = ordinary.cast::<IAudioProcessingObjectRT>().unwrap();
            assert_eq!(
                ordinary.cast::<IUnknown>().unwrap().as_raw(),
                ordinary_rt.cast::<IUnknown>().unwrap().as_raw()
            );
            drop((ordinary, ordinary_rt));
            assert_eq!(OBJECTS.load(Ordering::Acquire), baseline);

            let refs = Arc::new(AtomicU32::new(1));
            let host = Box::into_raw(Box::new(Host {
                table: &HOST,
                refs: refs.clone(),
                private: OnceLock::new(),
            }));
            let controller = unsafe { IUnknown::from_raw(host.cast()) };
            let mut out = ptr::dangling_mut::<c_void>();
            let denied = unsafe {
                (factory.vtable().CreateInstance)(
                    factory.as_raw(),
                    controller.as_raw(),
                    &IAudioProcessingObject::IID,
                    &mut out,
                )
            };
            assert_eq!(denied, E_NOINTERFACE);
            assert!(out.is_null());
            let private: IUnknown = unsafe { factory.CreateInstance(&controller).unwrap() };
            drop(factory);
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            assert_ne!(private.as_raw(), controller.as_raw());
            assert_eq!(
                private.cast::<IUnknown>().unwrap().as_raw(),
                private.as_raw()
            );
            assert_eq!(
                private.cast::<IClassFactory>().unwrap_err().code(),
                E_NOINTERFACE
            );
            assert_eq!(refs.load(Ordering::Acquire), 1);
            let apo = private.cast::<IAudioProcessingObject>().unwrap();
            unsafe { (*host).private.set(private).unwrap() };
            assert_eq!(refs.load(Ordering::Acquire), 2);
            let config = apo.cast::<IAudioProcessingObjectConfiguration>().unwrap();
            let rt = config.cast::<IAudioProcessingObjectRT>().unwrap();
            let fx = rt.cast::<IAudioSystemEffects>().unwrap();
            assert_eq!(refs.load(Ordering::Acquire), 5);
            for identity in [
                apo.cast::<IUnknown>().unwrap(),
                config.cast::<IUnknown>().unwrap(),
                rt.cast::<IUnknown>().unwrap(),
                fx.cast::<IUnknown>().unwrap(),
            ] {
                assert_eq!(identity.as_raw(), controller.as_raw());
            }
            assert_eq!(refs.load(Ordering::Acquire), 5);
            let clone = rt.clone();
            assert_eq!(refs.load(Ordering::Acquire), 6);
            drop(clone);
            unsafe {
                let registration = apo.GetRegistrationProperties().unwrap();
                let registered_class = (*registration).clsid;
                CoTaskMemFree(Some(registration.cast()));
                assert_eq!(registered_class, class);
                assert_eq!(apo.GetLatency().unwrap(), 0);
                assert_eq!(
                    config.UnlockForProcess().unwrap_err().code(),
                    APOERR_ALREADY_UNLOCKED
                );
                assert_eq!(rt.CalcOutputFrames(99), 99);
            }
            check_audio(unsafe { (*host).private.get().unwrap() }, &config, &rt);
            drop((controller, apo, config, fx));
            assert_eq!(refs.load(Ordering::Acquire), 1);
            assert_eq!(DllCanUnloadNow(), S_FALSE);
            assert_eq!(unsafe { rt.CalcInputFrames(123) }, 123);
            drop(rt); // final public Release tears down host, inner and effect
            assert_eq!(refs.load(Ordering::Acquire), 0);
            assert_eq!(DllCanUnloadNow(), S_OK);
        }
    }
}
