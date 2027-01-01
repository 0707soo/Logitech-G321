//! A user-confirmed, single-use channel to a headless copy of this installed
//! GUI. Local named pipe only. No listening service, disk rendezvous, inherited
//! handle, impersonation, or shell command supplied by the peer. The random
//! pipe *address* on the command line is public; it is not an authenticator.
//!
//! Bind both live process handles and the Windows logon session first. The
//! editor then supplies a fresh key inside that channel. Both peers must prove
//! possession and agree on an independently inspected endpoint + old value.
//! Only fixed-layout, validated EQ settings follow. No reconnect or retry.
use super::{
    endpoint::{self, Endpoint},
    output_session::{self, Target},
    wide,
};
use g321_peq::{Filter, Kind, MAX_FILTERS, Preamp};
use g321_settings::Settings;
use std::{
    ffi::OsString,
    fmt::Write,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, Cryptography::*, SECURITY_ATTRIBUTES},
        Storage::FileSystem::*,
        System::{Com::*, IO::*, Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
        UI::Shell::IsUserAnAdmin,
    },
    core::w,
};

type Checked<T> = Result<T, String>;
const FLAG: &str = "--g321-live";
const FAILED: &str = "실시간 적용 연결을 확인할 수 없습니다. 장치와 권한을 확인하세요.";
const ENDED: &str = "실시간 적용이 종료되었습니다. 자동으로 다시 적용하지 않습니다.";
const CHANGED: &str = "G321 장치 또는 출력 설정이 변경되었습니다. 새로 고친 후 다시 시도하세요.";
const NOT_SAVED: &str = "G321 출력 저장을 확인하지 못했습니다. 출력 상태를 확인하세요.";
const FRAME: usize = 19 + BAND * MAX_FILTERS;
const TIMEOUT: Duration = Duration::from_secs(8);

fn ensure(ok: bool) -> Checked<()> {
    if ok { Ok(()) } else { Err(FAILED.into()) }
}

fn random() -> Checked<[u8; 32]> {
    let mut bytes = [0; 32];
    ensure(
        unsafe {
            BCryptGenRandom(
                null_mut(),
                bytes.as_mut_ptr(),
                32,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        } >= 0,
    )?;
    Ok(bytes)
}

fn address() -> Checked<String> {
    let mut name = String::new();
    for byte in random()? {
        write!(&mut name, "{byte:02x}").expect("writing to String");
    }
    Ok(name)
}

fn pipe_name(address: &str) -> Checked<Vec<u16>> {
    ensure(address.len() == 64 && address.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Ok(wide(&format!(r"\\.\pipe\G321-Live-{address}")))
}

fn owned(handle: HANDLE) -> Checked<OwnedHandle> {
    ensure(handle != INVALID_HANDLE_VALUE && !handle.is_null())?;
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn server(name: &str) -> Checked<Arc<OwnedHandle>> {
    let name = pipe_name(name)?;
    unsafe {
        let mut sd = null_mut();
        ensure(
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GA;;;OW)"),
                SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            ) != 0,
        )?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let file = CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            1000,
            &security,
        );
        LocalFree(sd);
        owned(file).map(Arc::new)
    }
}

struct Channel {
    pipe: Arc<OwnedHandle>,
    // Keep the process object alive throughout the session. A recycled PID
    // or another invocation of the GUI must never be accepted as the peer.
    peer: OwnedHandle,
}

impl Channel {
    fn accept(pipe: Arc<OwnedHandle>, child: OwnedHandle) -> Checked<Self> {
        let channel = Self { pipe, peer: child };
        channel.io(
            |file, op| unsafe {
                let connected = ConnectNamedPipe(file, op);
                if connected != 0 {
                    return Ok(true);
                }
                let error = GetLastError();
                if error == ERROR_PIPE_CONNECTED {
                    // The elevated copy can connect before ShellExecuteEx returns.
                    return Ok(true);
                }
                ensure(error == ERROR_IO_PENDING)?;
                Ok(false)
            },
            true,
        )?;
        let (mut pid, mut session) = (0, 0);
        unsafe {
            ensure(
                GetNamedPipeClientProcessId(channel.file(), &mut pid) != 0
                    && GetNamedPipeClientSessionId(channel.file(), &mut session) != 0,
            )?;
        }
        channel.verify(pid, session)?;
        Ok(channel)
    }

    fn connect(name: &str, pid: u32, trusted: &Path) -> Checked<Self> {
        let path = pipe_name(name)?;
        unsafe {
            let peer = owned(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            ))?;
            let mut image = [0u16; 1024];
            let mut n = image.len() as u32;
            ensure(
                QueryFullProcessImageNameW(peer.as_raw_handle(), 0, image.as_mut_ptr(), &mut n)
                    != 0,
            )?;
            ensure(
                OsString::from_wide(&image[..n as usize]).eq_ignore_ascii_case(trusted.as_os_str()),
            )?;
            let pipe = owned(CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
                null_mut(),
            ))?;
            let channel = Self {
                pipe: Arc::new(pipe),
                peer,
            };
            let (mut actual, mut session) = (0, 0);
            ensure(
                GetNamedPipeServerProcessId(channel.file(), &mut actual) != 0
                    && GetNamedPipeServerSessionId(channel.file(), &mut session) != 0,
            )?;
            channel.verify(actual, session)?;
            ensure(
                SetNamedPipeHandleState(channel.file(), &PIPE_READMODE_MESSAGE, null(), null())
                    != 0,
            )?;
            Ok(channel)
        }
    }

    fn file(&self) -> HANDLE {
        self.pipe.as_raw_handle()
    }

    fn verify(&self, pid: u32, session: u32) -> Checked<()> {
        let mut current = 0;
        unsafe {
            ensure(
                pid != 0
                    && GetProcessId(self.peer.as_raw_handle()) == pid
                    && ProcessIdToSessionId(GetCurrentProcessId(), &mut current) != 0
                    && session == current
                    && self.connected(),
            )
        }
    }

    fn connected(&self) -> bool {
        unsafe {
            WaitForSingleObject(self.peer.as_raw_handle(), 0) == WAIT_TIMEOUT
                && PeekNamedPipe(
                    self.file(),
                    null_mut(),
                    0,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                ) != 0
        }
    }

    // One outstanding operation per end. Always drain a cancelled operation
    // before freeing its OVERLAPPED, event or caller-owned buffer. Never on UI.
    fn io(
        &self,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> Checked<bool>,
        connecting: bool,
    ) -> Checked<usize> {
        unsafe {
            let event = owned(CreateEventW(null(), 1, 0, null()))?;
            let mut op = OVERLAPPED {
                hEvent: event.as_raw_handle(),
                ..Default::default()
            };
            if start(self.file(), &mut op)? {
                return Ok(0);
            }
            let mut bytes = 0;
            if GetOverlappedResultEx(self.file(), &op, &mut bytes, TIMEOUT.as_millis() as u32, 0)
                == 0
            {
                CancelIoEx(self.file(), &op);
                GetOverlappedResult(self.file(), &op, &mut bytes, 1);
                return Err(ENDED.into());
            }
            ensure(connecting || bytes > 0)?;
            Ok(bytes as usize)
        }
    }

    fn send(&self, msg: &[u8]) -> Checked<()> {
        ensure(!msg.is_empty() && msg.len() <= FRAME)?;
        let wrote = self.io(
            |file, op| unsafe {
                ensure(
                    WriteFile(file, msg.as_ptr(), msg.len() as u32, null_mut(), op) != 0
                        || GetLastError() == ERROR_IO_PENDING,
                )?;
                Ok(false)
            },
            false,
        )?;
        ensure(wrote == msg.len())
    }

    fn recv(&self) -> Checked<Vec<u8>> {
        let mut buf = [0u8; FRAME];
        let size = self.io(
            |file, op| unsafe {
                ensure(
                    ReadFile(file, buf.as_mut_ptr(), FRAME as u32, null_mut(), op) != 0
                        || GetLastError() == ERROR_IO_PENDING,
                )?;
                Ok(false)
            },
            false,
        )?;
        Ok(buf[..size].to_vec())
    }
}

fn proof(key: &[u8; 32], challenge: &[u8; 32], role: u8, pin: &[u8]) -> Checked<[u8; 32]> {
    let mut input = b"G321-Live-v1".to_vec();
    input.push(role);
    input.extend_from_slice(challenge);
    input.extend_from_slice(pin);
    let mut result = [0; 32];
    ensure(
        unsafe {
            BCryptHash(
                BCRYPT_HMAC_SHA256_ALG_HANDLE,
                key.as_ptr(),
                32,
                input.as_ptr(),
                input.len() as u32,
                result.as_mut_ptr(),
                32,
            )
        } >= 0,
    )?;
    Ok(result)
}

fn verify_proof(expected: &[u8; 32], actual: &[u8]) -> Checked<()> {
    if actual.len() != 32
        || actual
            .iter()
            .zip(expected)
            .fold(0, |diff, (a, b)| diff | (a ^ b))
            != 0
    {
        return Err(CHANGED.into());
    }
    Ok(())
}

fn authenticate_editor(channel: &Channel, pin: &[u8]) -> Checked<()> {
    let key = random()?;
    channel.send(&key)?;
    let reply = channel.recv()?;
    ensure(reply.len() == 64)?;
    let challenge = reply[..32].try_into().map_err(|_| FAILED)?;
    verify_proof(&proof(&key, &challenge, b'B', pin)?, &reply[32..])?;
    channel.send(&proof(&key, &challenge, b'E', pin)?)?;
    ensure(channel.recv()? == b"OK")
}

fn authenticate_broker(channel: &Channel, pin: &[u8]) -> Checked<()> {
    let key = channel.recv()?.try_into().map_err(|_| FAILED)?;
    let challenge = random()?;
    let mut reply = challenge.to_vec();
    reply.extend_from_slice(&proof(&key, &challenge, b'B', pin)?);
    channel.send(&reply)?;
    verify_proof(&proof(&key, &challenge, b'E', pin)?, &channel.recv()?)?;
    channel.send(b"OK")
}

// No JSON parser, paths, operation names, or registry data on the wire.
// sequence | version | bypass | preamp kind | preamp | N fixed-width bands.
// Empty body = heartbeat only. No replay, skip or retransmission.
const BAND: usize = 26;
const _: () = assert!(8 + 11 + BAND * MAX_FILTERS <= FRAME);
fn encode(seq: u64, settings: &Settings) -> Checked<Vec<u8>> {
    settings.validate()?;
    let mut bytes = seq.to_le_bytes().to_vec();
    let (manual, db) = match settings.preamp {
        Preamp::Auto => (0, 0.0),
        Preamp::Manual(value) => (1, value),
    };
    bytes.extend_from_slice(&[1, settings.bypass as u8, manual]);
    bytes.extend_from_slice(&db.to_le_bytes());
    for band in &settings.bands {
        bytes.push(match band.kind {
            Kind::Peak => 0,
            Kind::LowShelf => 1,
            Kind::HighShelf => 2,
            Kind::LowPass => 3,
            Kind::HighPass => 4,
        });
        bytes.push(band.enabled as u8);
        for value in [band.hz, band.gain_db, band.q] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    Ok(bytes)
}

fn number(data: &[u8]) -> Checked<f64> {
    let n = f64::from_le_bytes(data.try_into().map_err(|_| FAILED)?);
    ensure(n.is_finite())?;
    Ok(n)
}

fn decode(seq: u64, msg: &[u8]) -> Checked<Option<Settings>> {
    ensure(msg.len() <= FRAME && seq != 0 && msg.starts_with(&seq.to_le_bytes()))?;
    if msg.len() == 8 {
        return Ok(None);
    }
    ensure(msg.len() >= 19 && msg[8] == 1 && msg[9] <= 1)?;
    let gain = number(&msg[11..19])?;
    let preamp = match msg[10] {
        0 if gain.to_bits() == 0 => Preamp::Auto,
        1 => Preamp::Manual(gain),
        _ => return Err(FAILED.into()),
    };
    let data = &msg[19..];
    ensure(data.len().is_multiple_of(BAND) && data.len() <= MAX_FILTERS * BAND)?;
    let mut bands = Vec::new();
    for item in data.as_chunks::<BAND>().0 {
        let kind = match item[0] {
            0 => Kind::Peak,
            1 => Kind::LowShelf,
            2 => Kind::HighShelf,
            3 => Kind::LowPass,
            4 => Kind::HighPass,
            _ => return Err(FAILED.into()),
        };
        ensure(item[1] <= 1)?;
        bands.push(Filter {
            kind,
            enabled: item[1] != 0,
            hz: number(&item[2..10])?,
            gain_db: number(&item[10..18])?,
            q: number(&item[18..26])?,
        });
    }
    let settings = Settings {
        version: 1,
        bypass: msg[9] != 0,
        preamp,
        bands,
    };
    settings.validate()?;
    Ok(Some(settings))
}

fn com<T>(run: impl FnOnce() -> Checked<T>) -> Checked<T> {
    ensure(unsafe { CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED as u32) } >= 0)?;
    let result = run();
    unsafe { CoUninitialize() };
    result
}

fn serve(channel: &Channel) -> Checked<()> {
    let mut expected = endpoint::inspect()?;
    let target = Target::authorize(&expected)?;
    authenticate_broker(channel, &expected.binding()?)?;
    for seq in 1..u64::MAX {
        let frame = channel.recv()?;
        if let Some(settings) = decode(seq, &frame)? {
            let started = Instant::now();
            expected = endpoint::publish_to(&target, &expected, &settings, false, || {
                started.elapsed() > Duration::from_secs(5) || !channel.connected()
            })?;
        }
        channel.send(&seq.to_le_bytes())?;
    }
    Ok(())
}

fn broker(pid: &str, name: &str) -> Checked<()> {
    ensure(!output_session::testing() && unsafe { IsUserAnAdmin() } != 0)?;
    let trusted = output_session::installed_exe()?;
    let parent = pid.parse::<u32>().map_err(|_| FAILED)?;
    ensure(parent != 0 && parent != std::process::id() && parent.to_string() == pid)?;
    let channel = Arc::new(Channel::connect(name, parent, &trusted)?);
    let worker = channel.clone();
    // An unresponsive audio API must not strand an elevated helper when the
    // ordinary window is closed. Returning from this dedicated process's main
    // thread also ends any stuck worker; no external processes are stopped.
    let task = std::thread::Builder::new()
        .spawn(move || com(|| serve(&worker)))
        .map_err(|_| FAILED)?;
    while !task.is_finished() && channel.connected() {
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(())
}

/// Always consume this mode, even for invalid or cancelled launches. It must
/// never fall through into the elevated editor, tray, or personal file store.
pub fn try_run_from_args() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new(FLAG)) {
        return false;
    }
    if let (Some(pid), Some(name), None) = (args.next(), args.next(), args.next())
        && let (Some(pid), Some(name)) = (pid.to_str(), name.to_str())
    {
        let _ = broker(pid, name);
    }
    true
}

pub enum Event {
    Ready,
    Applied(Endpoint),
    Ended(String),
}

pub struct Session {
    original: Endpoint,
    pipe: Arc<OwnedHandle>,
    cancelled: Arc<AtomicBool>,
    tx: SyncSender<Settings>,
    rx: Receiver<Event>,
    ready: bool,
}

fn editor(
    original: &Endpoint,
    pipe: Arc<OwnedHandle>,
    name: &str,
    stop: &AtomicBool,
    events: &Sender<Event>,
    changes: Receiver<Settings>,
) -> Checked<()> {
    let pin = original.binding()?;
    let child = com(|| {
        if endpoint::inspect()?.binding()? != pin || stop.load(Ordering::Acquire) {
            return Err(CHANGED.into());
        }
        output_session::launch(&format!("{FLAG} {} {name}", std::process::id()))
    })?;
    ensure(!stop.load(Ordering::Acquire))?;
    let channel = Channel::accept(pipe, child)?;
    authenticate_editor(&channel, &pin)?;
    events.send(Event::Ready).map_err(|_| ENDED)?;
    for seq in 1..u64::MAX {
        let setting = match changes.recv_timeout(Duration::from_secs(2)) {
            Ok(setting) => Some(setting),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        ensure(!stop.load(Ordering::Acquire))?;
        let request = if let Some(s) = &setting {
            encode(seq, s)?
        } else {
            seq.to_le_bytes().to_vec()
        };
        let reply = channel.send(&request).and_then(|()| channel.recv());
        if reply.as_deref() != Ok(seq.to_le_bytes().as_slice()) {
            return Err(if setting.is_some() { NOT_SAVED } else { ENDED }.into());
        }
        if let Some(s) = setting {
            events
                .send(Event::Applied(original.acknowledged(&s)?))
                .map_err(|_| ENDED)?;
        }
    }
    Ok(())
}

impl Session {
    pub fn request(original: &Endpoint) -> Checked<Self> {
        ensure(!output_session::testing())?;
        original.binding()?;
        let name = address()?;
        let pipe = server(&name)?;
        let worker = pipe.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        let expected = original.clone();
        let (tx, changes) = mpsc::sync_channel(1);
        let (events, rx) = mpsc::channel();
        std::thread::Builder::new()
            .spawn(move || {
                let result = editor(&expected, worker.clone(), &name, &stop, &events, changes);
                unsafe { DisconnectNamedPipe(worker.as_raw_handle()) };
                let _ = events.send(Event::Ended(result.err().unwrap_or_else(|| ENDED.into())));
            })
            .map_err(|_| FAILED)?;
        Ok(Self {
            original: original.clone(),
            pipe,
            cancelled,
            tx,
            rx,
            ready: false,
        })
    }

    pub fn matches(&self, endpoint: &Endpoint) -> bool {
        endpoint.registered() && self.original.same_output(endpoint)
    }

    pub fn submit(&mut self, settings: Settings) -> Checked<()> {
        ensure(self.ready && !output_session::testing())?;
        settings.validate()?;
        self.tx.try_send(settings).map_err(|_| ENDED)?;
        self.ready = false;
        Ok(())
    }

    pub fn poll(&mut self) -> Option<Event> {
        let event = match self.rx.try_recv() {
            Ok(event) => event,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Event::Ended(ENDED.into()),
        };
        self.ready = !matches!(event, Event::Ended(_));
        Some(event)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        unsafe { DisconnectNamedPipe(self.pipe.as_raw_handle()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise real kernel pipe framing and peer/session APIs within this
    // test process. Never launch another program or touch any audio endpoint.
    fn pair() -> Checked<(Channel, Channel)> {
        let id = std::process::id();
        let name = address()?;
        let server = server(&name)?;
        let client = Channel::connect(&name, id, &std::env::current_exe().unwrap())?;
        let child = unsafe {
            owned(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                id,
            ))?
        };
        Ok((Channel::accept(server, child)?, client))
    }

    #[test]
    fn private_pipe_authenticates_frames_and_closes() -> Checked<()> {
        let (editor, broker) = pair()?;
        assert!(editor.verify(0, 0).is_err());
        assert!(broker.verify(std::process::id(), u32::MAX).is_err());
        let worker = std::thread::spawn(move || -> Checked<()> {
            authenticate_broker(&broker, b"fixture")?;
            let eq = decode(1, &broker.recv()?)?.unwrap();
            assert_eq!(eq.bands.len(), 5);
            broker.send(&1u64.to_le_bytes())?;
            assert!(broker.recv().is_err());
            assert!(!broker.connected());
            Ok(())
        });
        authenticate_editor(&editor, b"fixture")?;
        editor.send(&encode(1, &Settings::default())?)?;
        assert_eq!(editor.recv()?, 1u64.to_le_bytes());
        unsafe { DisconnectNamedPipe(editor.file()) };
        worker.join().unwrap()
    }

    #[test]
    fn changed_pin_failed_proof_and_bad_pipe_address_are_rejected() -> Checked<()> {
        let (editor, broker) = pair()?;
        let worker = std::thread::spawn(move || authenticate_broker(&broker, b"after"));
        assert!(authenticate_editor(&editor, b"before").is_err());
        drop(editor);
        assert!(worker.join().unwrap().is_err());
        let key = random()?;
        let challenge = random()?;
        let expected = proof(&key, &challenge, b'E', b"snapshot")?;
        for wrong in [
            proof(&random()?, &challenge, b'E', b"snapshot")?,
            proof(&key, &random()?, b'E', b"snapshot")?,
            proof(&key, &challenge, b'B', b"snapshot")?,
        ] {
            assert!(verify_proof(&expected, &wrong).is_err());
        }
        assert!(verify_proof(&expected, &expected[..31]).is_err());
        for invalid in ["", "..", "abc", "long\\name", &"z".repeat(64)] {
            assert!(pipe_name(invalid).is_err());
        }
        Ok(())
    }

    #[test]
    fn protocol_only_accepts_exact_bounded_settings_or_heartbeat() -> Checked<()> {
        let mut eq = Settings::default();
        for (filter, kind) in eq.bands.iter_mut().zip([
            Kind::Peak,
            Kind::LowShelf,
            Kind::HighShelf,
            Kind::LowPass,
            Kind::HighPass,
        ]) {
            filter.kind = kind;
        }
        eq.bands.resize(MAX_FILTERS, eq.bands[0]);
        eq.bypass = true;
        let seq = 21u64;
        for preamp in [Preamp::Manual(-1.25), Preamp::Auto] {
            eq.preamp = preamp;
            let frame = encode(seq, &eq)?;
            let roundtrip = decode(seq, &frame)?.unwrap();
            assert_eq!(encode(seq, &roundtrip)?, frame);
            assert!(decode(seq - 1, &frame).is_err());
            assert!(decode(seq + 1, &frame).is_err());
            assert!(decode(seq, &frame[..frame.len() - 1]).is_err());
            for index in [8, 9, 10, 19, 20] {
                let mut bad = frame.clone();
                bad[index] = 0xff;
                assert!(decode(seq, &bad).is_err());
            }
            for hz in [f64::NAN, f64::INFINITY, 20001.0] {
                let mut bad = frame.clone();
                bad[21..29].copy_from_slice(&hz.to_le_bytes());
                assert!(decode(seq, &bad).is_err());
            }
            let mut huge = frame;
            huge.extend_from_slice(&[0; BAND]);
            assert!(decode(seq, &huge).is_err());
            huge.resize(FRAME + 1, 0);
            assert!(decode(seq, &huge).is_err());
        }
        assert!(decode(seq, &seq.to_le_bytes())?.is_none());
        assert!(decode(0, &0u64.to_le_bytes()).is_err());
        assert!(decode(seq, b"").is_err());
        assert!(decode(seq, b"/other/path").is_err());
        eq.version = 3;
        assert!(encode(seq, &eq).is_err());
        Ok(())
    }
}
