using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.Cryptography;
using System.Security.Principal;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32;

internal static partial class Setup
{
#if PREVIEW4_RECOVERY
    private static readonly bool RecoveryOnly = true;
#else
    private static readonly bool RecoveryOnly = false;
#endif

    private const string ResourceName = "G321.Setup.Payload.zip";
    private const string Preview6Resource = "G321.Setup.Preview6Payload.zip";
    private const string ManifestName = "SHA256SUMS.txt";
    private const int FileLimit = 12 * 1024 * 1024;
    private const int TotalLimit = 24 * 1024 * 1024;
    private static readonly string[] PayloadNames = {
        "g321-control-gui.exe", "g321-control.exe", "g321_apo.dll",
        "THIRD-PARTY-NOTICES.txt", "BUILD-INFO.txt",
        "preset/Default.json", "preset/Presence + Treble.json", "preset/Bass Boost.json",
        "preset/Talking.json", "preset/Gaming.json", "preset/SOURCES.md"
    };

    private static int Main(string[] args)
    {
        bool interactive = args.Length == 0;
        bool delegated = args.Length == 1 && (args[0] == "--elevated-install" || args[0] == "--elevated-remove" || args[0] == "--elevated-remove-preview6");
        try
        {
            Console.OutputEncoding = new UTF8Encoding(false);
            string action = interactive ? PromptAction() : args.Length == 1 ? args[0] : "";
            if (delegated) action = "--" + args[0].Substring("--elevated-".Length);
            if (action == "--quit") return 0;
            switch (action)
            {
                case "--help":
                    Console.WriteLine(RecoveryOnly ? "--verify | --plan | --self-test | --remove" : "--verify | --plan | --device-check | --self-test | --install | --remove");
                    return 0;
                case "--self-test":
                    TestPayload();
                    TestRegistry();
                    TestFiles();
                    TestAudioService();
                    TestAudioConsent();
                    TestInstalledProcesses();
                    Console.WriteLine("PASS: native installer self-tests (temporary files and synthetic data only).");
                    return 0;
                case "--verify":
                    ReadPayload();
                    if (HasPreview6Recovery()) ReadPayload(Preview6Resource);
                    Console.WriteLine("PASS: embedded file inventory, SHA-256 and Windows x64 images. No setup was performed.");
                    return 0;
                case "--plan":
                    ReadPayload();
                    if (HasPreview6Recovery()) ReadPayload(Preview6Resource);
                    Console.WriteLine("Windows 10 22H2 또는 Windows 11 24H2·25H2 x64와 G321 LIGHTSPEED USB 수신기 한 대가 필요합니다.");
                    Console.WriteLine("G321 출력에만 자체 EQ 효과를 등록합니다. 드라이버나 Windows 보호 설정은 변경하지 않습니다.");
                    Console.WriteLine(RecoveryOnly ? "이 복구 도구는 preview.4 제거만 지원합니다. 지금은 PC를 변경하지 않았습니다." : "이 단계에서는 설치하지 않았습니다.");
                    return 0;
                case "--device-check":
                    CheckPlatform();
                    FindTarget();
                    Console.WriteLine("G321 LIGHTSPEED 재생 장치를 찾았습니다. 설정은 변경하지 않았습니다.");
                    return 0;
                case "--install":
                case "--remove":
                case "--remove-preview6":
                    bool prior6 = action == "--remove-preview6";
                    if (prior6 && !HasPreview6Recovery())
                        throw new InvalidOperationException("이 설치 파일에는 preview.6 제거 복구가 없습니다.");
                    if (RecoveryOnly && action == "--install")
                        throw new InvalidOperationException("이 복구 도구는 preview.4 제거만 지원합니다.");
                    CheckPlatform();
                    Dictionary<string, byte[]> files = ReadPayload(prior6 ? Preview6Resource : ResourceName);
                    if (!Administrator())
                    {
                        if (delegated) throw new InvalidOperationException("관리자 권한이 필요합니다.");
                        var elevatedAction = "--elevated-" + action.Substring(2);
                        var info = new ProcessStartInfo(Assembly.GetEntryAssembly().Location, elevatedAction);
                        info.UseShellExecute = true;
                        info.Verb = "runas";
                        info.WorkingDirectory = Environment.GetFolderPath(Environment.SpecialFolder.Windows);
                        using (Process elevated = Process.Start(info))
                        {
                            if (elevated == null) throw new InvalidOperationException("관리자 권한 요청을 시작하지 못했습니다.");
                            elevated.WaitForExit();
                            if (elevated.ExitCode == 0) Console.WriteLine("작업이 완료되었습니다.");
                            else Console.Error.WriteLine("설치 또는 제거가 완료되지 않았습니다. 관리자 창의 오류를 확인하세요.");
                            return elevated.ExitCode;
                        }
                    }
                    bool updated = false;
                    using (var gate = new Mutex(false, @"Global\G321Control-Package-D22C0B6A"))
                    {
                        bool owned = false;
                        try
                        {
                            try { owned = gate.WaitOne(0); }
                            catch (AbandonedMutexException) { owned = true; }
                            if (!owned) throw new InvalidOperationException("다른 G321 설치 작업이 진행 중입니다.");
                            bool askAudio = (interactive || delegated) && !Console.IsInputRedirected;
                            if (action == "--install")
                            {
                                bool restarted = RemoveWithAudioRetry(delegate { updated = Install(files, askAudio); }, askAudio);
                                if (!restarted) ActivateAudio(askAudio);
                            }
                            else RemoveWithAudioRetry(prior6 ? (Action)delegate { RemovePreview6(files, askAudio); }
                                : delegate { Remove(files, askAudio); }, askAudio);
                        }
                        finally { if (owned) gate.ReleaseMutex(); }
                    }
                    ShowCompletion(action, updated);
                    return 0;
                default:
                    Console.Error.WriteLine("알 수 없는 명령입니다. --help를 사용하세요.");
                    return 2;
            }
        }
        catch (Win32Exception e)
        {
            Console.Error.WriteLine(e.NativeErrorCode == 1223 ? "관리자 권한 요청을 취소했습니다." : e.Message);
            return 1;
        }
        catch (Exception e)
        {
            Console.Error.WriteLine("작업 중단: " + e.Message);
            return 1;
        }
        finally
        {
            if ((interactive || delegated) && !Console.IsInputRedirected)
            {
                Console.WriteLine("Enter를 누르면 닫힙니다.");
                Console.ReadLine();
            }
        }
    }

    private sealed class PendingApoDelete : IOException
    {
        internal PendingApoDelete(Exception cause)
            : base("EQ DLL 교체 또는 정리를 마치지 못했습니다. 작업 기록을 보존했습니다. "
                + "재생 앱을 종료하고 Windows Audio를 다시 시작한 뒤 같은 EXE에서 하던 작업을 다시 실행하세요. "
                + cause.Message, cause) { }
    }

    private static bool ConfirmAudioRestart(bool allowPrompt, TextReader input, TextWriter output)
    {
        if (!allowPrompt) return false;
        output.Write("PC의 재생·녹음이 잠시 끊깁니다. Windows Audio만 다시 시작할까요? [y/N]: ");
        string reply = (input.ReadLine() ?? "").Trim();
        return String.Equals(reply, "y", StringComparison.OrdinalIgnoreCase) || reply == "예";
    }

    private static void ActivateAudio(bool allowPrompt)
    {
        if (!ConfirmAudioRestart(allowPrompt, Console.In, Console.Out))
        {
            Console.WriteLine("Windows Audio는 다시 시작하지 않았습니다. 필요한 경우 서비스만 직접 다시 시작할 수 있습니다.");
            return;
        }

        try
        {
            RestartWindowsAudio();
            Console.WriteLine("Windows Audio를 다시 시작했습니다. 재생 앱을 다시 열어 실제 EQ를 확인하세요.");
        }
        catch (Exception error)
        {
            Console.Error.WriteLine("설치는 완료됐지만 Windows Audio를 다시 시작하지 못했습니다: " + error.Message);
        }
    }

    private static bool RemoveWithAudioRetry(Action remove, bool allowPrompt)
    {
        try { remove(); return false; }
        catch (PendingApoDelete cleanup)
        {
            Console.Error.WriteLine("Windows가 이전 EQ DLL을 사용 중입니다.");
            if (!ConfirmAudioRestart(allowPrompt, Console.In, Console.Out)) throw;
            try { RestartWindowsAudio(); }
            catch (Exception error)
            {
                throw new IOException("Windows Audio를 다시 시작하지 못했습니다. 설치 작업 기록은 보존했습니다. "
                    + error.Message, cleanup);
            }
            // At most one retry, using the same verified pending journal.
            remove();
            return true;
        }
    }

    private static void TestAudioConsent()
    {
        foreach (string input in new[] { "", "n", "yes", " y no ", "1" })
            if (ConfirmAudioRestart(true, new StringReader(input), TextWriter.Null))
                throw new InvalidOperationException("Explicit audio restart consent was not required.");
        foreach (string input in new[] { "y", "Y", " 예 " })
        {
            if (!ConfirmAudioRestart(true, new StringReader(input), TextWriter.Null)
                || ConfirmAudioRestart(false, new StringReader(input), TextWriter.Null))
                throw new InvalidOperationException("Audio restart consent was not scoped to an interactive session.");
        }
    }


    private static void ShowCompletion(string action, bool updated)
    {
        if (action == "--install")
        {
            Console.WriteLine(updated ? "G321 Control 업데이트를 확인했습니다. 개인 프리셋은 유지됩니다." : "G321 앱과 EQ 효과를 등록했습니다. G321을 재생 장치로 선택하고 실제 소리를 확인하세요.");
            Console.WriteLine(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
                @"G321 Control\App\g321-control-gui.exe"));
        }
        else Console.WriteLine("직접 등록한 EQ 효과와 앱을 제거했습니다. 개인 프리셋은 유지됩니다.");
    }

    private static string PromptAction()
    {
        Console.WriteLine(RecoveryOnly ? "G321 Control | preview.4 제거 복구" : "G321 Control | EQ 직접 등록 시험판");
        Console.WriteLine(RecoveryOnly ? "1. 파일 검사   2. preview.4 제거   0. 닫기" : "1. 설치 전 확인   2. 설치 / 업데이트   3. 제거   0. 닫기");
        if (HasPreview6Recovery()) Console.WriteLine("4. preview.6 제거 복구");
        Console.Write("번호를 입력하세요: ");
        switch ((Console.ReadLine() ?? "").Trim())
        {
            case "1": return "--plan";
            case "2": return RecoveryOnly ? "--remove" : "--install";
            case "3": return RecoveryOnly ? "--quit" : "--remove";
            case "4": return HasPreview6Recovery() ? "--remove-preview6" : "--quit";
            default: return "--quit";
        }
    }

    private static bool Administrator()
    {
        using (var identity = WindowsIdentity.GetCurrent())
        {
            return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
        }
    }

    private static void CheckPlatform()
    {
        using (RegistryKey platform = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64))
        using (RegistryKey os = platform.OpenSubKey(@"SOFTWARE\Microsoft\Windows NT\CurrentVersion"))
        using (RegistryKey env = platform.OpenSubKey(@"SYSTEM\CurrentControlSet\Control\Session Manager\Environment"))
        {
            string build = os == null ? null : os.GetValue("CurrentBuildNumber") as string;
            string type = os == null ? null : os.GetValue("InstallationType") as string;
            string arch = env == null ? null : env.GetValue("PROCESSOR_ARCHITECTURE") as string;
            if (!Environment.Is64BitProcess || type != "Client" || arch != "AMD64"
                || (build != "19045" && build != "26100" && build != "26200"))
                throw new PlatformNotSupportedException("Windows 10 22H2 또는 Windows 11 24H2·25H2 x64가 필요합니다.");
        }
    }

    private static bool HasPreview6Recovery()
    {
        return !RecoveryOnly && Assembly.GetEntryAssembly().GetManifestResourceInfo(Preview6Resource) != null;
    }

    private static Dictionary<string, byte[]> ReadPayload(string resource = ResourceName)
    {
        using (Stream input = Assembly.GetEntryAssembly().GetManifestResourceStream(resource))
        {
            if (input == null) throw new InvalidDataException("설치 파일 안에 앱 패키지가 없습니다.");
            return ReadPayloadArchive(input, true);
        }
    }

    private static Dictionary<string, byte[]> ReadPayloadArchive(Stream input, bool checkImages)
    {
        var allowed = new HashSet<string>(PayloadNames, StringComparer.Ordinal);
        allowed.Add(ManifestName);
        var files = new Dictionary<string, byte[]>(StringComparer.Ordinal);
        int total = 0;
        using (var zip = new ZipArchive(input, ZipArchiveMode.Read, true))
        {
            if (zip.Entries.Count != allowed.Count) throw new InvalidDataException("설치 파일 목록이 일치하지 않습니다.");
            foreach (ZipArchiveEntry entry in zip.Entries)
            {
                if (!allowed.Remove(entry.FullName) || entry.Length <= 0 || entry.Length > FileLimit
                    || total + entry.Length > TotalLimit)
                    throw new InvalidDataException("허용되지 않거나 크기가 잘못된 설치 파일입니다.");
                var bytes = new byte[(int)entry.Length];
                using (Stream stream = entry.Open())
                {
                    int offset = 0;
                    while (offset < bytes.Length)
                    {
                        int count = stream.Read(bytes, offset, bytes.Length - offset);
                        if (count == 0) throw new InvalidDataException("설치 파일이 잘렸습니다.");
                        offset += count;
                    }
                    if (stream.ReadByte() != -1) throw new InvalidDataException("설치 파일 크기가 일치하지 않습니다.");
                }
                files.Add(entry.FullName, bytes);
                total += bytes.Length;
            }
        }
        var manifest = Encoding.ASCII.GetString(files[ManifestName]);
        files.Remove(ManifestName);
        var checkedNames = new HashSet<string>(StringComparer.Ordinal);
        using (var reader = new StringReader(manifest))
        {
            string line;
            while ((line = reader.ReadLine()) != null)
            {
                Match match = Regex.Match(line, @"\A([a-f0-9]{64})  (.+)\z", RegexOptions.CultureInvariant);
                byte[] bytes;
                if (!match.Success || !checkedNames.Add(match.Groups[2].Value)
                    || !files.TryGetValue(match.Groups[2].Value, out bytes) || PayloadHash(bytes) != match.Groups[1].Value)
                    throw new InvalidDataException("설치 파일 체크섬이 일치하지 않습니다.");
            }
        }
        if (checkedNames.Count != files.Count) throw new InvalidDataException("설치 파일 체크섬이 누락되었습니다.");
        if (checkImages)
        {
            CheckImage(files["g321-control-gui.exe"], false);
            CheckImage(files["g321-control.exe"], false);
            CheckImage(files["g321_apo.dll"], true);
        }
        return files;
    }

    private static string PayloadHash(byte[] bytes)
    {
        using (var sha = SHA256.Create()) return BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-", "").ToLowerInvariant();
    }

    private static void CheckImage(byte[] bytes, bool dll)
    {
        if (bytes.Length < 90 || BitConverter.ToUInt16(bytes, 0) != 0x5a4d)
            throw new InvalidDataException("Windows 프로그램 형식이 아닙니다.");
        int pe = BitConverter.ToInt32(bytes, 60);
        if (pe < 64 || pe > bytes.Length - 26 || BitConverter.ToUInt32(bytes, pe) != 0x4550
            || BitConverter.ToUInt16(bytes, pe + 4) != 0x8664 || BitConverter.ToUInt16(bytes, pe + 24) != 0x20b
            || ((BitConverter.ToUInt16(bytes, pe + 22) & 0x2000) != 0) != dll)
            throw new InvalidDataException("Windows x64 실행 파일 또는 EQ DLL 형식이 잘못됐습니다.");
        if (dll)
        {
            var exports = ReadExports(bytes, pe);
            if (!exports.Contains("G321DirectRegistrationBuild")
                || !exports.Contains("DllGetClassObject") || !exports.Contains("DllCanUnloadNow"))
                throw new InvalidDataException("직접 등록용 EQ DLL의 내보내기 목록이 맞지 않습니다.");
        }
    }

    private static HashSet<string> ReadExports(byte[] bytes, int pe)
    {
        try
        {
            int optional = pe + 24;
            int optionalSize = BitConverter.ToUInt16(bytes, pe + 20);
            int sections = BitConverter.ToUInt16(bytes, pe + 6);
            if (optionalSize < 120 || sections < 1 || sections > 96
                || (long)optional + optionalSize + sections * 40 > bytes.Length)
                throw new InvalidDataException();
            uint export = BitConverter.ToUInt32(bytes, optional + 112);
            uint size = BitConverter.ToUInt32(bytes, optional + 116);
            if (export == 0 || size < 40) throw new InvalidDataException();
            int table = RvaOffset(bytes, optional + optionalSize, sections, export, 40);
            uint count = BitConverter.ToUInt32(bytes, table + 24);
            uint names = BitConverter.ToUInt32(bytes, table + 32);
            if (count == 0 || count > 4096) throw new InvalidDataException();
            int pointers = RvaOffset(bytes, optional + optionalSize, sections, names, (int)count * 4);
            var found = new HashSet<string>(StringComparer.Ordinal);
            for (int i = 0; i < count; i++)
            {
                uint address = BitConverter.ToUInt32(bytes, pointers + i * 4);
                int start = RvaOffset(bytes, optional + optionalSize, sections, address, 1);
                int end = start;
                while (end < bytes.Length && end - start < 192 && bytes[end] != 0) end++;
                if (end == bytes.Length || end == start || end - start == 192)
                    throw new InvalidDataException();
                RvaOffset(bytes, optional + optionalSize, sections, address, end - start + 1);
                found.Add(Encoding.ASCII.GetString(bytes, start, end - start));
            }
            return found;
        }
        catch (ArgumentException)
        {
            throw new InvalidDataException("EQ DLL의 내보내기 정보를 읽을 수 없습니다.");
        }
    }

    private static int RvaOffset(byte[] image, int table, int count, uint address, int length)
    {
        for (int i = 0; i < count; i++)
        {
            int s = table + 40 * i;
            long start = BitConverter.ToUInt32(image, s + 12);
            long rawLength = BitConverter.ToUInt32(image, s + 16);
            long rawStart = BitConverter.ToUInt32(image, s + 20);
            long offset = address - start;
            if (offset >= 0 && offset + length <= rawLength && rawStart + offset + length <= image.Length)
                return (int)(rawStart + offset);
        }
        throw new InvalidDataException("EQ DLL의 내보내기 주소가 올바르지 않습니다.");
    }


    private static void TestPayload()
    {
        var sample = new byte[] { 1, 2, 3 };
        using (var mem = new MemoryStream())
        {
            var manifest = new StringBuilder();
            using (var zip = new ZipArchive(mem, ZipArchiveMode.Create, true))
            {
                foreach (string name in PayloadNames)
                {
                    using (Stream output = zip.CreateEntry(name).Open()) output.Write(sample, 0, sample.Length);
                    manifest.Append(PayloadHash(sample)).Append("  ").Append(name).Append('\n');
                }
                byte[] bytes = Encoding.ASCII.GetBytes(manifest.ToString());
                using (Stream output = zip.CreateEntry(ManifestName).Open()) output.Write(bytes, 0, bytes.Length);
            }
            mem.Position = 0;
            if (ReadPayloadArchive(mem, false).Count != PayloadNames.Length) throw new InvalidOperationException("Payload fixture failed.");
            mem.Position = 0;
            try { ReadPayloadArchive(mem, true); }
            catch (InvalidDataException) { return; }
            throw new InvalidOperationException("Invalid executable fixture accepted.");
        }
    }
}
