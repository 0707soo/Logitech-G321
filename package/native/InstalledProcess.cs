using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using Microsoft.Win32.SafeHandles;

internal static partial class Setup
{
    // The caller first verifies the installed journal, receipts and file trees.
    // Hashes here are from the *installed* inventory, not the incoming payload.
    private static void CheckInstalledProcesses(string app, string guiHash, string cliHash,
        bool allowClose, bool allowForce)
    {
        InstalledProcess.Check(app, guiHash, cliHash, allowClose, allowForce);
    }

    private static void TestInstalledProcesses()
    {
        InstalledProcess.Fixtures();
    }

    private sealed class InstalledProcess : IDisposable
    {
        private const uint QueryAndWait = 0x00101000; // SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION
        private const uint Terminate = 1, QueryToken = 8, TokenSessionId = 12;
        private const uint WaitTimeout = 258, Owner = 4, CloseMessage = 0x0010;
        private const string Gui = "g321-control-gui.exe", Cli = "g321-control.exe";
        private const string Stop = "설치된 G321 Control을 트레이와 출력 창까지 종료한 후 다시 시도하세요.";
        private const string Unverified = "실행 중인 G321 Control의 경로, 파일 또는 사용자 정보를 확인할 수 없어 종료하지 않았습니다.";
        private const string OtherUser = "다른 사용자 또는 세션에서 G321 Control을 사용 중입니다. 해당 세션에서 먼저 종료하세요.";

        private sealed class Handle : SafeHandleZeroOrMinusOneIsInvalid
        {
            public Handle() : base(true) { }
            protected override bool ReleaseHandle() { return CloseHandle(handle); }
        }

        [DllImport("kernel32.dll", ExactSpelling = true)]
        private static extern bool CloseHandle(IntPtr handle);
        [DllImport("kernel32.dll", ExactSpelling = true)]
        private static extern int GetCurrentProcessId();
        [DllImport("kernel32.dll", ExactSpelling = true, SetLastError = true)]
        private static extern Handle OpenProcess(uint access, bool inherit, int pid);
        [DllImport("kernel32.dll", ExactSpelling = true, CharSet = CharSet.Unicode)]
        private static extern bool QueryFullProcessImageNameW(Handle process, uint flags, StringBuilder text, ref int size);
        [DllImport("kernel32.dll", ExactSpelling = true)]
        private static extern uint WaitForSingleObject(Handle process, uint milliseconds);
        [DllImport("kernel32.dll", ExactSpelling = true)]
        private static extern bool TerminateProcess(Handle process, uint code);
        [DllImport("kernelbase.dll", ExactSpelling = true)]
        private static extern bool CompareObjectHandles(Handle first, Handle second);
        [DllImport("advapi32.dll", ExactSpelling = true)]
        private static extern bool OpenProcessToken(Handle process, uint access, out Handle token);
        [DllImport("advapi32.dll", ExactSpelling = true)]
        private static extern bool GetTokenInformation(Handle token, uint kind, out uint value, uint size, out uint used);

        private delegate bool WindowCallback(IntPtr window, IntPtr parameter);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool EnumWindows(WindowCallback callback, IntPtr parameter);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern IntPtr GetWindow(IntPtr window, uint command);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern IntPtr GetDlgItem(IntPtr window, int id);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool IsWindowEnabled(IntPtr window);
        [DllImport("user32.dll", ExactSpelling = true)]
        private static extern bool PostMessageW(IntPtr window, uint message, IntPtr w, IntPtr l);

        private readonly int pid;
        private readonly Handle process;
        private readonly string image;
        private readonly FileStream pinned;

        private InstalledProcess(int id, Handle handle, string path, FileStream file)
        {
            pid = id;
            process = handle;
            image = path;
            pinned = file;
        }

        public void Dispose()
        {
            pinned.Dispose();
            process.Dispose();
        }

        private static bool Running(Handle handle, uint timeout)
        {
            uint result = WaitForSingleObject(handle, timeout);
            if (result == 0) return false;
            if (result == WaitTimeout) return true;
            throw new IOException(Unverified);
        }

        private static string Image(Handle handle)
        {
            int size = 32768;
            var path = new StringBuilder(size);
            if (!QueryFullProcessImageNameW(handle, 0, path, ref size))
            {
                if (!Running(handle, 0)) return null;
                throw new IOException(Unverified);
            }
            return path.ToString();
        }

        private static bool Exact(string a, string b)
        {
            return !String.IsNullOrEmpty(a) && String.Equals(a, b, StringComparison.OrdinalIgnoreCase);
        }

        private static bool SameUser(Handle handle)
        {
            Handle token;
            if (!OpenProcessToken(handle, QueryToken, out token)) throw new IOException(Unverified);
            using (token)
            using (var self = Process.GetCurrentProcess())
            using (var current = WindowsIdentity.GetCurrent())
            using (var owner = new WindowsIdentity(token.DangerousGetHandle()))
            {
                uint session, used;
                if (!GetTokenInformation(token, TokenSessionId, out session, sizeof(uint), out used)
                    || used != sizeof(uint)) throw new IOException(Unverified);
                return InScope(self.SessionId, session, current.User, owner.User);
            }
        }

        private static bool InScope(int current, uint session, SecurityIdentifier self, SecurityIdentifier owner)
        {
            return current > 0 && current == session && self != null && self.Equals(owner);
        }

        // Only exact installed paths are candidates. A successful match holds
        // the executable open without write/delete sharing until the final wait.
        private static FileStream Pin(string app, string image, string expected)
        {
            string root = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
            if (String.IsNullOrEmpty(root) || !Exact(app, Path.Combine(root, @"G321 Control\App"))
                || (!Exact(image, Path.Combine(app, Gui)) && !Exact(image, Path.Combine(app, Cli))))
                throw new IOException(Unverified);
            DirectFiles.VerifyPath(root, true, false);
            DirectFiles.VerifyPath(Path.Combine(root, "G321 Control"), true, false);
            DirectFiles.VerifyPath(app, true, false);
            DirectFiles.VerifyPath(image, false, false);
            var file = new FileStream(image, FileMode.Open, FileAccess.Read, FileShare.Read);
            try
            {
                if (file.Length <= 0 || file.Length > FileLimit) throw new IOException(Unverified);
                using (var sha = SHA256.Create())
                {
                    string actual = BitConverter.ToString(sha.ComputeHash(file)).Replace("-", "");
                    if (!Exact(actual, expected)) throw new IOException(Unverified);
                }
                return file;
            }
            catch { file.Dispose(); throw; }
        }

        private static void Collect(List<InstalledProcess> found, string app, string name, string hash)
        {
            string path = Path.Combine(app, name);
            Process[] candidates = Process.GetProcessesByName(Path.GetFileNameWithoutExtension(name));
            try
            {
                foreach (Process candidate in candidates)
                {
                    int id = candidate.Id;
                    Handle handle = OpenProcess(QueryAndWait, false, id);
                    try
                    {
                        if (handle.IsInvalid)
                        {
                            if (Marshal.GetLastWin32Error() == 87) continue; // PID already gone
                            throw new IOException(Unverified);
                        }
                        if (!Running(handle, 0) || !Exact(Image(handle), path)) continue;
                        if (id == GetCurrentProcessId()) throw new IOException(Unverified);
                        if (!SameUser(handle)) throw new IOException(OtherUser);
                        var match = new InstalledProcess(id, handle, path, Pin(app, path, hash));
                        found.Add(match);
                        handle = null; // ownership transferred to match
                    }
                    finally { if (handle != null) handle.Dispose(); }
                }
            }
            finally { foreach (Process candidate in candidates) candidate.Dispose(); }
        }

        private bool StillOurs()
        {
            if (!Running(process, 0)) return false;
            if (!Exact(Image(process), image) || !SameUser(process))
            {
                if (!Running(process, 0)) return false;
                throw new IOException(Unverified);
            }
            return true;
        }

        private bool IsEditor(IntPtr window)
        {
            int owner;
            return GetWindowThreadProcessId(window, out owner) != 0 && owner == pid
                && GetWindow(window, Owner) == IntPtr.Zero
                && GetDlgItem(window, 217) != IntPtr.Zero && GetDlgItem(window, 225) != IntPtr.Zero;
        }

        private void RequestClose()
        {
            if (!Exact(Path.GetFileName(image), Gui) || !StillOurs()) return;
            // The tray dialog is hidden, so MainWindowHandle is insufficient.
            // Never close a console host, an owned prompt or a different PID.
            var windows = new List<IntPtr>();
            if (!EnumWindows(delegate(IntPtr window, IntPtr unused) {
                if (IsEditor(window)) windows.Add(window);
                return true;
            }, IntPtr.Zero)) throw new IOException(Unverified);
            foreach (IntPtr window in windows)
            {
                if (StillOurs() && IsWindowEnabled(window) && IsEditor(window))
                    PostMessageW(window, CloseMessage, IntPtr.Zero, IntPtr.Zero);
            }
            // A live broker has no dialog. Let it observe its editor's pipe
            // closure and exit. A CLI can finish normally during the same wait.
        }

        private void Force()
        {
            if (!StillOurs()) return;
            // Do not request terminate rights until after explicit consent.
            // Compare kernel objects, not just numeric PIDs, before acting.
            using (Handle kill = OpenProcess(Terminate, false, pid))
            {
                if (!Running(process, 0)) return;
                if (kill.IsInvalid || !CompareObjectHandles(process, kill))
                    throw new IOException(Unverified);
                if (!TerminateProcess(kill, 1) && Running(process, 0)) throw new IOException(Stop);
            }
        }

        private static int Remaining(List<InstalledProcess> apps, int timeout)
        {
            var clock = Stopwatch.StartNew();
            foreach (InstalledProcess app in apps)
                Running(app.process, (uint)Math.Max(0L, timeout - clock.ElapsedMilliseconds));
            return apps.FindAll(p => Running(p.process, 0)).Count;
        }

        private static bool Confirm(bool allow, bool interactive, TextReader input, TextWriter output, int count)
        {
            if (!allow || !interactive || count <= 0) return false;
            output.Write("G321 Control 프로세스 {0}개가 아직 실행 중입니다. 강제로 종료하면 저장하지 않은 편집값이 사라집니다. 강제 종료할까요? [y/N]: ", count);
            string answer = (input.ReadLine() ?? "").Trim();
            return String.Equals(answer, "y", StringComparison.OrdinalIgnoreCase) || answer == "예";
        }

        internal static void Check(string app, string guiHash, string cliHash, bool allowClose, bool allowForce)
        {
            var matches = new List<InstalledProcess>();
            try
            {
                // Authenticate all matching installed processes before asking
                // even the first one to exit. Other copies remain untouched.
                Collect(matches, app, Gui, guiHash);
                Collect(matches, app, Cli, cliHash);
                if (matches.Count == 0) return;
                if (!allowClose) throw new IOException(Stop);
                foreach (InstalledProcess match in matches) match.RequestClose();
                int count = Remaining(matches, 6000);
                if (count > 0)
                {
                    bool interactive = Environment.UserInteractive && !Console.IsInputRedirected && !Console.IsOutputRedirected;
                    if (!Confirm(allowForce, interactive, Console.In, Console.Out, count)) throw new IOException(Stop);
                    foreach (InstalledProcess match in matches) match.Force();
                    if (Remaining(matches, 3000) > 0) throw new IOException(Stop);
                }
            }
            finally { foreach (InstalledProcess match in matches) match.Dispose(); }
            // A process launched during confirmation was never authorized.
            Check(app, guiHash, cliHash, false, false);
        }

        internal static void Fixtures()
        {
            const string path = @"C:\Program Files\G321 Control\App\g321-control-gui.exe";
            var self = new SecurityIdentifier("S-1-5-21-1-2-3-1001");
            var other = new SecurityIdentifier("S-1-5-21-1-2-3-1002");
            if (!Exact(path, path.ToUpperInvariant())
                || Exact(path, @"C:\Portable\g321-control-gui.exe")
                || Exact(path, path + ".old") || Exact(path, null)
                || !InScope(1, 1, self, self) || InScope(1, 1, self, other)
                || InScope(1, 2, self, self) || InScope(0, 0, self, self))
                throw new InvalidOperationException("Installed application scope fixture failed.");
            foreach (string answer in new[] { "", "no", "n", "yes", "예정" })
                if (Confirm(true, true, new StringReader(answer), TextWriter.Null, 1))
                    throw new InvalidOperationException("Unexpected forced close consent.");
            if (!Confirm(true, true, new StringReader("Y"), TextWriter.Null, 1)
                || !Confirm(true, true, new StringReader("예"), TextWriter.Null, 1)
                || Confirm(false, true, new StringReader("y"), TextWriter.Null, 1)
                || Confirm(true, false, new StringReader("y"), TextWriter.Null, 1)
                || Confirm(true, true, new StringReader("y"), TextWriter.Null, 0))
                throw new InvalidOperationException("Forced close consent fixture failed.");
        }
    }
}
