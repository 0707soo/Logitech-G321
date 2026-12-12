using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;

internal static partial class Setup
{
    internal static void RestartWindowsAudio() { AudioCycle.Restart(); }
    internal static void TestAudioService() { AudioCycle.SelfTest(); }

    // The installer owns the confirmation and elevation. Never stop dependent
    // services, change the startup type, or start an initially stopped service.
    private sealed class AudioCycle
    {
        private const uint Connect = 1, QueryConfig = 1, QueryStatus = 4, Start = 16, Stop = 32;
        private const uint StopControl = 1, AcceptStop = 1, AutoStart = 2, DemandStart = 3;
        private const int DependentsRunning = 1051, RequestTimeout = 1053, AlreadyRunning = 1056;
        private const int PollMs = 200, TimeoutMs = 15000;
        private enum State : uint { Stopped = 1, Starting = 2, Stopping = 3, Running = 4 }

        [StructLayout(LayoutKind.Sequential)]
        private struct Status
        {
            public uint ServiceType;
            public State Current;
            public uint Accepted, ExitCode, ServiceExitCode, CheckPoint, WaitHint;
        }

        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern IntPtr OpenSCManagerW(IntPtr machine, IntPtr database, uint access);
        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true, CharSet = CharSet.Unicode)]
        private static extern IntPtr OpenServiceW(IntPtr scm, string name, uint access);
        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern bool QueryServiceConfigW(IntPtr service, [Out] byte[] config, uint size, out uint needed);
        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern bool QueryServiceStatus(IntPtr service, out Status status);
        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern bool ControlService(IntPtr service, uint control, out Status status);
        [DllImport("advapi32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern bool StartServiceW(IntPtr service, uint count, IntPtr args);
        [DllImport("advapi32.dll", ExactSpelling = true)]
        private static extern bool CloseServiceHandle(IntPtr handle);

        private static Win32Exception Failure(string action, int error)
        {
            string message = error == DependentsRunning
                ? "다른 서비스가 Windows Audio를 사용 중이라 중지할 수 없습니다. 다른 서비스는 중지하지 않았습니다."
                : "Windows Audio " + action + " 실패: " + new Win32Exception(error).Message;
            return new Win32Exception(error, message + " (오류 " + error + ")");
        }

        internal static void Restart()
        {
            IntPtr scm = OpenSCManagerW(IntPtr.Zero, IntPtr.Zero, Connect);
            if (scm == IntPtr.Zero) throw Failure("서비스 관리자 연결", Marshal.GetLastWin32Error());
            try
            {
                // Obtain both start and stop rights before sending any control.
                IntPtr service = OpenServiceW(scm, "Audiosrv", QueryConfig | QueryStatus | Start | Stop);
                if (service == IntPtr.Zero) throw Failure("서비스 열기", Marshal.GetLastWin32Error());
                try
                {
                    var timer = Stopwatch.StartNew();
                    new AudioCycle {
                        query = delegate {
                            Status status;
                            if (!QueryServiceStatus(service, out status))
                                throw Failure("상태 확인", Marshal.GetLastWin32Error());
                            return status;
                        },
                        startup = delegate {
                            // QUERY_SERVICE_CONFIGW has an 8 KiB limit. dwStartType is the second DWORD.
                            var data = new byte[8192];
                            uint needed;
                            if (!QueryServiceConfigW(service, data, (uint)data.Length, out needed))
                                throw Failure("시작 유형 확인", Marshal.GetLastWin32Error());
                            return BitConverter.ToUInt32(data, 4);
                        },
                        stop = delegate {
                            Status status;
                            if (!ControlService(service, StopControl, out status))
                                throw Failure("중지", Marshal.GetLastWin32Error());
                            return status;
                        },
                        start = delegate {
                            if (!StartServiceW(service, 0, IntPtr.Zero))
                                throw Failure("시작", Marshal.GetLastWin32Error());
                        },
                        now = () => timer.ElapsedMilliseconds,
                        pause = () => Thread.Sleep(PollMs)
                    }.Run();
                }
                finally { CloseServiceHandle(service); }
            }
            finally { CloseServiceHandle(scm); }
        }

        private Func<Status> query, stop;
        private Func<uint> startup;
        private Action start, pause;
        private Func<long> now;

        private State WaitFor(State expected, bool either)
        {
            long deadline = now() + TimeoutMs;
            for (;;)
            {
                Status status = query();
                if (status.Current == expected || (either && status.Current == State.Stopped))
                    return status.Current;
                if (now() >= deadline)
                    throw new TimeoutException("Windows Audio " + (expected == State.Running ? "실행" : "중지")
                        + " 상태를 제한 시간 안에 확인하지 못했습니다.");
                pause();
            }
        }

        private void StartAndVerify()
        {
            try { start(); }
            catch (Win32Exception e)
            {
                if (e.NativeErrorCode != AlreadyRunning) throw;
            }
            WaitFor(State.Running, false);
        }

        private void Run()
        {
            Status initial = query();
            if (initial.Current == State.Stopped)
                throw new InvalidOperationException("Windows Audio가 이미 중지되어 있어 시작하지 않았습니다.");
            if (initial.Current != State.Running || (initial.Accepted & AcceptStop) == 0)
                throw new InvalidOperationException("지금은 Windows Audio를 재시작할 수 없습니다. 서비스 상태를 확인하세요.");
            uint mode = startup();
            if (mode != AutoStart && mode != DemandStart)
                throw new InvalidOperationException("Windows Audio를 다시 시작할 수 없는 설정이라 중지하지 않았습니다.");

            bool restore = false;
            try
            {
                Status result;
                try { result = stop(); }
                catch (Win32Exception e)
                {
                    // A timeout can leave the outcome of the stop request uncertain.
                    restore = e.NativeErrorCode == RequestTimeout;
                    throw;
                }
                restore = true;
                if (result.Current != State.Stopped) WaitFor(State.Stopped, false);
                StartAndVerify();
            }
            catch (Exception failure)
            {
                if (!restore) throw;
                try
                {
                    // One recovery attempt. Never send a second stop or start
                    // during a pending transition.
                    if (WaitFor(State.Running, true) == State.Stopped) StartAndVerify();
                }
                catch (Exception recovery)
                {
                    throw new InvalidOperationException(failure.Message + " " + recovery.Message
                        + " Windows Audio가 실행 중인지 확인하지 못했습니다. 서비스 관리에서 Windows Audio 상태를 확인하세요.", failure);
                }
                throw new InvalidOperationException(failure.Message + " 현재 Windows Audio는 실행 중입니다.", failure);
            }
        }

        internal static void SelfTest()
        {
            // No service handles, OS queries, or real delays in the fixtures.
            long clock = 0;
            int stops = 0, starts = 0;
            var running = new Status { Current = State.Running, Accepted = AcceptStop };
            var stopped = new Status { Current = State.Stopped };
            var stopping = new Status { Current = State.Stopping };
            var starting = new Status { Current = State.Starting };
            Status current = running;
            var fake = new AudioCycle {
                query = () => current,
                startup = () => AutoStart,
                stop = delegate { stops++; return current = stopping; },
                start = delegate { starts++; current = starting; },
                now = () => clock,
                pause = delegate {
                    clock += PollMs;
                    current = current.Current == State.Stopping ? stopped : running;
                }
            };
            Action<string, int, int> check = delegate(string expectedError, int stopCount, int startCount) {
                stops = starts = 0;
                clock = 0;
                string error = null;
                try { fake.Run(); }
                catch (Exception e) { error = e.Message; }
                if (stops != stopCount || starts != startCount || clock > TimeoutMs * 3
                    || (expectedError == null ? error != null : error == null || !error.Contains(expectedError)))
                    throw new InvalidOperationException("Audio service fixture failed: " + expectedError + " / " + error);
            };
            check(null, 1, 1);
            if (current.Current != State.Running || clock != 2 * PollMs)
                throw new InvalidOperationException("Audio service transitions were not verified.");
            current = stopped;
            check("이미 중지", 0, 0);
            current = stopping;
            check("서비스 상태", 0, 0);
            current = new Status { Current = State.Running };
            check("서비스 상태", 0, 0);
            current = running;
            fake.startup = () => 4;
            check("설정", 0, 0);
            fake.startup = () => DemandStart;
            fake.stop = delegate { stops++; throw Failure("중지", DependentsRunning); };
            check("다른 서비스", 1, 0);
            fake.stop = delegate { stops++; current = stopped; throw Failure("중지", RequestTimeout); };
            check("실행 중입니다", 1, 1);
            fake.stop = delegate { stops++; return current = stopped; };
            fake.start = delegate {
                if (++starts == 1) throw Failure("시작", 5);
                current = running;
            };
            check("실행 중입니다", 1, 2);
            fake.start = delegate { starts++; throw Failure("시작", 5); };
            check("서비스 관리에서", 1, 2);
            current = running;
            fake.stop = delegate { stops++; return current = stopping; };
            fake.pause = delegate { clock += PollMs; };
            check("제한 시간", 1, 0);
            if (clock != TimeoutMs * 2) throw new InvalidOperationException("Audio service wait was not bounded.");
            current = running;
            fake.stop = delegate { stops++; return current = stopped; };
            fake.start = delegate { starts++; current = starting; };
            check("서비스 관리에서", 1, 1);
        }
    }
}
