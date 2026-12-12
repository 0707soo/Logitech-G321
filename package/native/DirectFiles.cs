using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Text.RegularExpressions;

internal static partial class Setup
{
    // Program.Main owns the shared package mutex for both operations.
    internal static void Install(Dictionary<string, byte[]> files)
    {
        new DirectFiles(files).Deploy();
    }

    internal static void Remove(Dictionary<string, byte[]> files)
    {
        new DirectFiles(files).Restore();
    }

    // Only the explicit removal action can pass the verified preview.6 payload.
    private static void RemovePreview6(Dictionary<string, byte[]> files)
    {
        new DirectFiles(files, true).Restore();
    }

    internal static void TestFiles()
    {
        DirectFiles.Fixtures();
    }

    private sealed class DirectFiles
    {
        private const string DllName = "g321_apo.dll";
        private const string Receipt = "installation.txt";
        private const string PackageId = "G321-Control-Direct-Native-1";
        private const string Admin = "S-1-5-32-544";
        private const string SystemSid = "S-1-5-18";
        private const string Installer = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";
        private const int RecordLimit = 8192;

        private readonly Dictionary<string, byte[]> files;
        private readonly string root, legacy, previous, normal, recovery, state;
        private readonly string backups, app, direct, dll, pending, active, manifest;
        private readonly bool preview6;

        internal DirectFiles(Dictionary<string, byte[]> payload, bool recoveringPreview6 = false)
        {
            if (!Administrator() || !Environment.Is64BitProcess)
                throw new UnauthorizedAccessException("64비트 관리자 권한으로 다시 실행하세요.");
            if (recoveringPreview6 && (RecoveryOnly || !payload.ContainsKey("BUILD-INFO.txt")))
                throw new InvalidOperationException("preview.6 제거 전용 설치 파일을 확인하세요.");
            preview6 = recoveringPreview6;
            files = payload;
            manifest = Manifest(payload);
            string programFiles = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
            if (programFiles.Length < 4 || programFiles[1] != ':' || programFiles[2] != '\\'
                || Path.GetFullPath(programFiles) != programFiles)
                throw new IOException("Program Files 경로를 확인할 수 없습니다.");
            VerifyPath(programFiles, true, false);
            root = Path.Combine(programFiles, "G321 Control");
            legacy = Path.Combine(root, "Backups");
            previous = Path.Combine(root, "NativeState-v2");
            normal = Path.Combine(root, "NativeState-v3");
            recovery = Path.Combine(root, "NativeRecovery-v6");
            state = preview6 ? recovery : RecoveryOnly ? previous : normal;
            backups = JournalFolder();
            app = Path.Combine(root, "App");
            direct = Path.Combine(root, "Direct");
            dll = Path.Combine(direct, DllName);
            pending = Path.Combine(backups, "Direct-native.pending");
            active = Path.Combine(backups, "Direct-native.active");
            CheckClosed();
        }

        private static bool HasRecord(string folder)
        {
            return Exists(Path.Combine(folder, "Direct-native.active"))
                || Exists(Path.Combine(folder, "Direct-native.pending"));
        }

        // Only inspect the directory itself until trust is established. An
        // individual FullControl grant invalidates v2 even with an admin owner.
        // Never read, move, repair or delete anything below an untrusted folder.
        private static bool TrustedPriorFolder(string folder, bool shared)
        {
            try
            {
                if (!Exists(folder)) return false;
                FileAttributes flags = File.GetAttributes(folder);
                if ((flags & (FileAttributes.Directory | FileAttributes.ReparsePoint)) != FileAttributes.Directory)
                    return false;
                // Only the older, shared Backups container may grant read/list.
                VerifyPath(folder, true, !shared, shared);
                return true;
            }
            catch (UnauthorizedAccessException) { return false; }
            catch (System.Security.SecurityException) { return false; }
        }

        private static void SelectRecord(ref string selected, string folder)
        {
            if (!HasRecord(folder)) return;
            if (selected != null)
                throw new InvalidDataException("두 폴더에 설치 기록이 남아 있어 작업을 중단했습니다.");
            selected = folder;
        }

        private string JournalFolder()
        {
            if (!Exists(root)) return state;
            VerifyPath(root, true, false);
            string selected = null;
            if (TrustedPriorFolder(legacy, true))
            {
                if (Exists(Path.Combine(legacy, "Direct-active.json")))
                    throw new IOException("이전 직접 등록 기록이 남아 있습니다. 해당 버전의 설치 파일로 제거하세요.");
                SelectRecord(ref selected, legacy);
            }
            if (TrustedPriorFolder(previous, false)) SelectRecord(ref selected, previous);
            else if (RecoveryOnly && Exists(previous))
                throw new UnauthorizedAccessException("preview.4 복구 경로의 소유자 또는 권한을 확인하세요: " + previous);

            foreach (string folder in new[] { normal, recovery })
            {
                if (!Exists(folder)) continue;
                VerifyPath(folder, true, folder != normal, folder == normal);
                SelectRecord(ref selected, folder);
            }
            if (selected == null || selected == state) return state;
            if (RecoveryOnly && selected == legacy) return legacy;
            if (preview6 && selected == previous) return previous;
            if (selected == recovery)
                throw new IOException("preview.6 제거 복구가 남아 있습니다. 같은 메뉴에서 제거를 다시 실행하세요.");
            throw new IOException("다른 버전의 설치 기록이 남아 있습니다. 해당 버전의 제거 도구를 사용하세요.");
        }

        private static void CheckClosed()
        {
            foreach (string name in new[] { "g321-control", "g321-control-gui" })
            {
                Process[] processes = Process.GetProcessesByName(name);
                foreach (Process p in processes) p.Dispose();
                if (processes.Length != 0)
                    throw new IOException("트레이와 출력 창을 포함해 G321 Control을 종료한 후 다시 시도하세요.");
            }
        }

        private static bool Exists(string path)
        {
            // File.Exists silently reports permission failures as 'missing'.
            try { File.GetAttributes(path); return true; }
            catch (FileNotFoundException) { return false; }
            catch (DirectoryNotFoundException) { return false; }
        }

        private static bool Trusted(SecurityIdentifier sid)
        {
            return sid != null && (sid.Value == Admin || sid.Value == SystemSid || sid.Value == Installer);
        }

        private static bool ProtectedAcl(RawSecurityDescriptor descriptor, bool restricted, bool readOnlyContainer = false)
        {
            if (!Trusted(descriptor.Owner) || descriptor.DiscretionaryAcl == null) return false;
            foreach (GenericAce entry in descriptor.DiscretionaryAcl)
            {
                if ((entry.AceFlags & AceFlags.InheritOnly) != 0 || entry.AceType == AceType.AccessDenied) continue;
                CommonAce grant = entry as CommonAce;
                if (entry.AceType != AceType.AccessAllowed || grant == null) return false;
                // Generic all/write; delete, change ACL/owner; file data, append,
                // extended attributes, attributes and delete-child access.
                if (Trusted(grant.SecurityIdentifier)) continue;
                if (restricted || (grant.AccessMask & 0x500D0156) != 0) return false;
                // Only read/list, traverse, read permissions and synchronize.
                // No unrecognized rights on a shared container.
                const int ReadExecute = unchecked((int)0xA01200A9);
                if (readOnlyContainer && (grant.AccessMask & ~ReadExecute) != 0) return false;
            }
            return true;
        }

        private static void VerifyPath(string path, bool directory, bool restricted, bool readOnlyContainer = false)
        {
            FileAttributes flags = File.GetAttributes(path);
            if ((flags & FileAttributes.ReparsePoint) != 0 || ((flags & FileAttributes.Directory) != 0) != directory)
                throw new IOException("링크이거나 종류가 다른 설치 경로입니다: " + path);
            const AccessControlSections sections = AccessControlSections.Owner | AccessControlSections.Access;
            FileSystemSecurity security = directory
                ? (FileSystemSecurity)Directory.GetAccessControl(path, sections)
                : File.GetAccessControl(path, sections);
            var descriptor = new RawSecurityDescriptor(security.GetSecurityDescriptorBinaryForm(), 0);
            if (!ProtectedAcl(descriptor, restricted, readOnlyContainer))
                throw new UnauthorizedAccessException("설치 경로의 소유자 또는 권한을 확인하세요: " + path);
        }

        private static string Descriptor(bool directory, bool restricted, bool audio)
        {
            string flags = directory ? "OICI" : "";
            string sddl = "O:BAG:BAD:P(A;" + flags + ";FA;;;SY)(A;" + flags + ";FA;;;BA)";
            if (!restricted) sddl += "(A;" + flags + ";0x1200A9;;;BU)";
            if (audio) sddl += "(A;" + flags + ";0x1200A9;;;LS)";
            return sddl;
        }

        // List/traverse only on the normal state directory itself, so browsing
        // it does not require an Explorer permission grant. No inheritance:
        // journal data is created with its own admin/SYSTEM-only DACL.
        private const string ListOnly = "(A;;0x1200A9;;;BU)";

        private static void CreateFolder(string path, bool restricted, bool audio, bool listOnly = false)
        {
            if (Exists(path)) throw new IOException("기존 경로는 덮어쓰지 않습니다: " + path);
            var security = new DirectorySecurity();
            security.SetSecurityDescriptorSddlForm(Descriptor(true, restricted, audio) + (listOnly ? ListOnly : ""));
            Directory.CreateDirectory(path, security);
            VerifyPath(path, true, restricted && !listOnly, listOnly);
        }

        private static void WriteNew(string path, byte[] bytes, bool restricted, bool audio)
        {
            var security = new FileSecurity();
            security.SetSecurityDescriptorSddlForm(Descriptor(false, restricted, audio));
            using (var stream = new FileStream(path, FileMode.CreateNew, FileSystemRights.Write,
                FileShare.None, 4096, FileOptions.WriteThrough, security))
            {
                stream.Write(bytes, 0, bytes.Length);
                stream.Flush(true);
            }
            CheckContent(path, bytes, restricted);
        }

        private static byte[] ReadBounded(string path, int limit, bool restricted)
        {
            VerifyPath(path, false, restricted);
            using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
            {
                if (stream.Length <= 0 || stream.Length > limit) throw new InvalidDataException("파일 크기 오류: " + path);
                byte[] result = new byte[(int)stream.Length];
                int offset = 0;
                while (offset < result.Length)
                {
                    int count = stream.Read(result, offset, result.Length - offset);
                    if (count == 0) throw new EndOfStreamException(path);
                    offset += count;
                }
                return result;
            }
        }

        private static void CheckContent(string path, byte[] expected, bool restricted)
        {
            if (PayloadHash(ReadBounded(path, expected.Length, restricted)) != PayloadHash(expected))
                throw new InvalidDataException("설치한 버전과 다르거나 파일이 변경되었습니다: " + path);
        }

        private static string Manifest(Dictionary<string, byte[]> payload)
        {
            var result = new StringBuilder();
            var names = new HashSet<string>(payload.Keys, StringComparer.Ordinal);
            foreach (string name in PayloadNames)
            {
                if (!names.Remove(name))
                {
                    if (name == "BUILD-INFO.txt") continue;
                    throw new InvalidDataException("설치 파일이 누락되었습니다: " + name);
                }
                if (payload[name] == null || payload[name].Length == 0)
                    throw new InvalidDataException("빈 설치 파일: " + name);
                result.Append(PayloadHash(payload[name])).Append("  ").Append(name).Append('\n');
            }
            if (names.Count != 0) throw new InvalidDataException("예상하지 않은 설치 파일입니다.");
            return result.ToString();
        }

        // No path from the journal is ever used. Only a canonical GUID nonce
        // is allowed to select one archive and the two private staging names.
        private sealed class Record
        {
            internal readonly string Id;
            internal readonly Target Device;
            internal readonly byte[] Bytes, Marker;

            internal Record(string nonce, Target target, string inventory)
            {
                Guid parsed;
                if (!Guid.TryParseExact(nonce, "N", out parsed) || parsed.ToString("N") != nonce
                    || !Guid.TryParseExact(target.Endpoint, "B", out parsed)
                    || target.Endpoint.Length != 38 || target.Parent.Length > 256
                    || !Regex.IsMatch(target.Parent, @"\AUSB\\VID_046D&PID_0B39&MI_00\\[a-zA-Z0-9&._-]+\z",
                        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant))
                    throw new InvalidDataException("G321 설치 기록의 장치 정보가 잘못되었습니다.");
                Id = nonce;
                Device = target;
                Bytes = Encoding.UTF8.GetBytes(PackageId + "\n" + Id + "\n" + target.Endpoint + "\n" + target.Parent + "\n" + inventory);
                Marker = Encoding.ASCII.GetBytes(PackageId + ":" + Id + ":" + PayloadHash(Bytes));
            }

            internal static Record Parse(byte[] bytes, string inventory)
            {
                string[] lines = Encoding.UTF8.GetString(bytes).Split('\n');
                if (lines.Length < 5 || lines[0] != PackageId) throw new InvalidDataException("설치 기록 형식 오류입니다.");
                var record = new Record(lines[1], new Target(lines[2], lines[3]), inventory);
                if (PayloadHash(record.Bytes) != PayloadHash(bytes))
                    throw new InvalidDataException("기록이 변경되었거나 설치 파일이 다릅니다. 설치에 사용한 동일한 EXE로 제거하세요.");
                return record;
            }
        }

        private string Archive(Record record)
        {
            return Path.Combine(backups, "Direct-native-" + record.Id + ".journal");
        }

        private string Stage(Record record, bool audio)
        {
            return Path.Combine(backups, "Direct-native-" + record.Id + (audio ? "-Direct" : "-App"));
        }

        private Dictionary<string, byte[]> Expected(Record record, bool audio)
        {
            var expected = new Dictionary<string, byte[]>(StringComparer.Ordinal);
            expected.Add(Receipt, record.Marker);
            foreach (string name in PayloadNames)
                if (name != "BUILD-INFO.txt" && (name == DllName) == audio)
                    expected.Add(name.Replace('/', '\\'), files[name]);
            return expected;
        }

        private void Prepare(Record record, bool audio)
        {
            string stage = Stage(record, audio);
            CreateFolder(stage, false, audio);
            if (!audio) CreateFolder(Path.Combine(stage, "preset"), false, false);
            foreach (var item in Expected(record, audio))
                WriteNew(Path.Combine(stage, item.Key), item.Value, false, audio);
            VerifyTree(record, stage, audio, true);
        }

        private void VerifyTree(Record record, string folder, bool audio, bool complete)
        {
            VerifyPath(folder, true, false);
            var expected = Expected(record, audio);
            foreach (string item in Directory.GetFileSystemEntries(folder))
            {
                string name = Path.GetFileName(item);
                if (!audio && name == "preset")
                {
                    VerifyPath(item, true, false);
                    foreach (string preset in Directory.GetFileSystemEntries(item))
                        ValidateEntry(expected, folder, Path.Combine("preset", Path.GetFileName(preset)));
                }
                else ValidateEntry(expected, folder, name);
            }
            if (complete && expected.Count != 0) throw new InvalidDataException("설치 파일이 누락되었습니다: " + folder);
            // A published folder always requires an exact ownership receipt.
            // An interrupted delete may leave only an empty private staging folder.
            if (expected.ContainsKey(Receipt) && (folder != Stage(record, audio)
                || Directory.GetFileSystemEntries(folder).Length != 0))
                throw new InvalidDataException("설치 소유 기록이 없습니다: " + folder);
        }

        private static void ValidateEntry(Dictionary<string, byte[]> expected, string folder, string name)
        {
            byte[] data;
            if (!expected.TryGetValue(name, out data))
                throw new InvalidDataException("설치 프로그램이 만든 파일이 아닙니다. 다른 곳에 보관한 후 다시 시도하세요: "
                    + Path.Combine(folder, name));
            CheckContent(Path.Combine(folder, name), data, false);
            expected.Remove(name);
        }

        private void CheckPair(Record record, bool audio)
        {
            string installed = audio ? direct : app;
            string stage = Stage(record, audio);
            if (Exists(installed))
            {
                if (Exists(stage)) throw new IOException("설치 파일과 임시 파일이 중복되어 작업을 중단합니다.");
                VerifyTree(record, installed, audio, true);
            }
            else if (Exists(stage)) VerifyTree(record, stage, audio, false);
        }

        private void Retire(Record record, bool audio)
        {
            string installed = audio ? direct : app;
            string stage = Stage(record, audio);
            if (Exists(installed))
            {
                VerifyTree(record, installed, audio, true);
                Directory.Move(installed, stage);
            }
            if (!Exists(stage)) return;
            VerifyTree(record, stage, audio, false);
            // Never recursively delete a folder, remove the receipt last, and
            // verify each remaining file again on an interrupted-cleanup retry.
            foreach (var item in Expected(record, audio))
            {
                string path = Path.Combine(stage, item.Key);
                if (item.Key == Receipt || !Exists(path)) continue;
                CheckContent(path, item.Value, false);
                try { File.Delete(path); }
                catch (UnauthorizedAccessException error)
                {
                    if (!audio || item.Key != DllName) throw;
                    if ((File.GetAttributes(path) & FileAttributes.ReadOnly) != 0)
                        throw new IOException("EQ DLL이 읽기 전용입니다. Windows Audio를 다시 시작해도 해결되지 않습니다. "
                            + error.Message, error);
                    throw new PendingApoDelete(error);
                }
                catch (IOException error)
                {
                    int code = error.HResult & 0xffff;
                    if (!audio || item.Key != DllName || (code != 32 && code != 33)) throw;
                    throw new PendingApoDelete(error);
                }
            }
            string preset = Path.Combine(stage, "preset");
            if (!audio && Exists(preset)) Directory.Delete(preset, false);
            string receipt = Path.Combine(stage, Receipt);
            if (Exists(receipt))
            {
                CheckContent(receipt, record.Marker, false);
                File.Delete(receipt);
            }
            Directory.Delete(stage, false);
        }

        private void PublishJournal(Record record, bool recovering = false)
        {
            string archive = Archive(record);
            string temp = archive + "." + Guid.NewGuid().ToString("N") + ".tmp";
            // An interrupted recovery may already have written its immutable archive.
            if (recovering && Exists(archive)) CheckContent(archive, record.Bytes, true);
            else WriteNew(archive, record.Bytes, true, false);
            WriteNew(temp, record.Bytes, true, false);
            // A reconstructed record must go straight to active. A crash before
            // Unregister must never leave a file-only cleanup instruction.
            File.Move(temp, recovering ? active : pending);
        }

        private Record Current(out bool registered)
        {
            if (JournalFolder() != backups)
                throw new InvalidDataException("설치 기록의 위치가 변경되어 작업을 중단했습니다.");
            // Even for an old installation, both files must still be private.
            registered = Exists(active);
            if (registered == Exists(pending))
                throw new InvalidDataException("설치 기록이 없거나 여러 개입니다. 설치했던 버전의 EXE를 사용하세요.");
            Record record = Record.Parse(ReadBounded(registered ? active : pending, RecordLimit, true), manifest);
            CheckContent(Archive(record), record.Bytes, true);
            return record;
        }

        internal void Deploy()
        {
            if (RecoveryOnly || preview6) throw new InvalidOperationException("이 복구 도구는 설치할 수 없습니다.");
            if (backups != state || Exists(app) || Exists(direct) || Exists(active) || Exists(pending))
                throw new IOException("기존 설치가 남아 있습니다. 해당 버전의 설치 파일로 먼저 제거하세요.");
            Target device = FindTarget();
            CheckNew(device, dll);
            if (!Exists(root)) CreateFolder(root, false, true);
            if (JournalFolder() != state || HasRecord(state))
                throw new IOException("설치 기록이 변경되어 설치를 중단했습니다.");
            if (!Exists(state)) CreateFolder(state, true, false, true);
            var record = new Record(Guid.NewGuid().ToString("N"), device, manifest);
            // Staging is write-protected. No installed path or registration is touched
            // until the complete trees and durable archive have been checked.
            Prepare(record, false);
            Prepare(record, true);
            PublishJournal(record);
            try
            {
                Directory.Move(Stage(record, false), app);
                Directory.Move(Stage(record, true), direct);
                VerifyTree(record, app, false, true);
                VerifyTree(record, direct, true, true);
                Target now = FindTarget();
                if (!String.Equals(device.Endpoint, now.Endpoint, StringComparison.OrdinalIgnoreCase)
                    || !String.Equals(device.Parent, now.Parent, StringComparison.OrdinalIgnoreCase))
                    throw new IOException("설치 중 G321 연결이 변경되었습니다.");
                CheckClosed();
                CheckNew(device, dll);
                CheckContent(pending, record.Bytes, true);
                // The registration agent checks all owners on both complete
                // and partial registrations. Pending-only cleanup is file-only.
                File.Move(pending, active);
                Register(device, dll);
            }
            catch (Exception error)
            {
                try { RestoreRecord(record.Id); }
                catch (Exception rollback)
                {
                    throw new IOException("설치 실패: " + error.Message + " 복구 미완료: " + rollback.Message
                        + " 재생 앱을 종료하고 같은 EXE에서 제거를 다시 실행하세요.", error);
                }
                throw;
            }
        }

        private static Record Reconstruct(byte[] appMarker, byte[] dllMarker, Target device, string inventory)
        {
            string[] parts = Encoding.ASCII.GetString(appMarker).Split(':');
            if (parts.Length != 3 || parts[0] != PackageId || parts[2].Length != 64
                || PayloadHash(appMarker) != PayloadHash(dllMarker))
                throw new InvalidDataException("앱과 EQ 모듈의 설치 소유 기록이 일치하지 않습니다.");
            // The receipt only provides a nonce, never a device, path or file list.
            // Rebuild every other byte from the original EXE and the live receiver.
            var expected = new Record(parts[1], device, inventory);
            if (PayloadHash(expected.Marker) != PayloadHash(appMarker))
                throw new InvalidDataException("설치 당시의 G321 수신기 또는 설치 파일이 일치하지 않습니다.");
            return expected;
        }

        private string RecoverMissingJournal()
        {
            if ((!RecoveryOnly && !preview6) || backups != state || JournalFolder() != state || HasRecord(state))
                throw new InvalidOperationException("기존 설치 기록을 덮어쓸 수 없습니다.");
            if (!Exists(app) || !Exists(direct))
                throw new InvalidDataException("복구할 앱과 EQ 모듈이 모두 있어야 합니다.");
            VerifyPath(app, true, false);
            VerifyPath(direct, true, false);
            byte[] appMarker = ReadBounded(Path.Combine(app, Receipt), 256, false);
            byte[] dllMarker = ReadBounded(Path.Combine(direct, Receipt), 256, false);
            Record record = Reconstruct(appMarker, dllMarker, FindTarget(), manifest);
            VerifyTree(record, app, false, true);
            VerifyTree(record, direct, true, true);
            string prior = preview6 ? previous : legacy;
            if (TrustedPriorFolder(prior, !preview6))
            {
                string old = Path.Combine(prior, Path.GetFileName(Archive(record)));
                if (Exists(old)) CheckContent(old, record.Bytes, true);
            }
            CheckClosed();
            if (JournalFolder() != state || HasRecord(state) || Exists(Stage(record, true)) || Exists(Stage(record, false)))
                throw new InvalidDataException("다른 설치 작업 또는 임시 파일이 남아 있습니다.");
            if (!Exists(state)) CreateFolder(state, true, false);
            PublishJournal(record, true);
            return record.Id;
        }

        internal void Restore()
        {
            string recovered = (RecoveryOnly || preview6) && backups == state && !HasRecord(state)
                ? RecoverMissingJournal() : null;
            RestoreRecord(recovered);
        }

        private void RestoreRecord(string transaction)
        {
            bool registered;
            Record record = Current(out registered);
            if (transaction != null && transaction != record.Id)
                throw new InvalidDataException("설치 기록이 작업 중 변경되었습니다.");
            CheckClosed();
            CheckPair(record, true);
            CheckPair(record, false);
            if (registered)
            {
                if (preview6)
                {
                    // An active preview.6 installation must still have both
                    // verified trees. Only pending (already unregistered) cleanup
                    // can resume from a partial stage without the receiver.
                    if (!Exists(app) || !Exists(direct))
                        throw new InvalidDataException("preview.6 설치 파일이 일부 누락되어 제거를 중단했습니다.");
                    Target live = FindTarget();
                    if (!String.Equals(live.Endpoint, record.Device.Endpoint, StringComparison.OrdinalIgnoreCase)
                        || !String.Equals(live.Parent, record.Device.Parent, StringComparison.OrdinalIgnoreCase))
                        throw new InvalidDataException("preview.6 설치 당시와 G321 연결이 다릅니다.");
                }
                Unregister(record.Device, dll);
                CheckContent(active, record.Bytes, true);
                File.Move(active, pending);
            }
            try
            {
                Retire(record, true);
                Retire(record, false);
                CheckContent(pending, record.Bytes, true);
                File.Delete(pending);
            }
            catch (PendingApoDelete) { throw; }
            catch (IOException error)
            {
                throw new IOException("파일 제거가 끝나지 않았습니다. 같은 EXE로 제거를 다시 실행하세요. "
                    + error.Message, error);
            }
        }

        private static void Reject(Action action)
        {
            try { action(); }
            catch (InvalidDataException) { return; }
            throw new InvalidOperationException("Invalid deployment fixture was accepted.");
        }

        internal static void Fixtures()
        {
            var sample = new Dictionary<string, byte[]>(StringComparer.Ordinal);
            foreach (string name in PayloadNames) sample.Add(name, Encoding.ASCII.GetBytes(name));
            string inventory = Manifest(sample);
            var device = new Target("{abcdef12-3456-7890-abcd-ef0123456789}", @"USB\VID_046D&PID_0B39&MI_00\fixture");
            var original = new Record(Guid.NewGuid().ToString("N"), device, inventory);
            Record read = Record.Parse(original.Bytes, inventory);
            if (read.Id != original.Id || PayloadHash(read.Marker) != PayloadHash(original.Marker)
                || read.Bytes.Length > RecordLimit) throw new InvalidOperationException("Journal round-trip failed.");
            Reconstruct(original.Marker, read.Marker, device, inventory);
            var wrongDevice = new Target(device.Endpoint, device.Parent + "2");
            Reject(delegate { Reconstruct(original.Marker, read.Marker, wrongDevice, inventory); });
            Reject(delegate { Reconstruct(original.Marker, read.Marker, device, inventory + "other"); });
            byte[] badMarker = (byte[])read.Marker.Clone();
            badMarker[badMarker.Length - 1] ^= 1;
            Reject(delegate { Reconstruct(original.Marker, badMarker, device, inventory); });
            Reject(delegate { Reconstruct(badMarker, badMarker, device, inventory); });
            sample.Add("../other", new byte[] { 1 });
            Reject(delegate { Manifest(sample); });
            sample.Remove("../other");
            sample[DllName] = new byte[] { 2 };
            Reject(delegate { Record.Parse(original.Bytes, Manifest(sample)); });
            sample.Remove(DllName);
            Reject(delegate { Manifest(sample); });
            Reject(delegate { new Record("../other", device, inventory); });
            byte[] changed = (byte[])original.Bytes.Clone();
            changed[changed.Length - 1] ^= 1;
            Reject(delegate { Record.Parse(changed, inventory); });
            var normal = new RawSecurityDescriptor(Descriptor(true, false, true));
            var adminOnly = new RawSecurityDescriptor(Descriptor(false, true, false));
            var listed = new RawSecurityDescriptor(Descriptor(true, true, false) + ListOnly);
            var writable = new RawSecurityDescriptor("O:BAG:BAD:P(A;;FA;;;BU)");
            var perUser = new RawSecurityDescriptor(
                "O:BAG:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;S-1-5-21-1-2-3-1001)");
            var foreign = new RawSecurityDescriptor("O:BUG:BAD:P(A;;FA;;;BA)");
            var inheritedRead = new RawSecurityDescriptor("O:BAG:BAD:(A;ID;0x1200A9;;;BU)(A;;FA;;;BA)");
            var deleteChild = new RawSecurityDescriptor("O:BAG:BAD:(A;ID;0x40;;;BU)(A;;FA;;;BA)");
            if (!ProtectedAcl(normal, false) || ProtectedAcl(normal, true) || !ProtectedAcl(adminOnly, true)
                || !ProtectedAcl(inheritedRead, false, true) || ProtectedAcl(inheritedRead, true)
                || ProtectedAcl(writable, false) || ProtectedAcl(foreign, false)
                || ProtectedAcl(writable, false, true) || ProtectedAcl(foreign, false, true)
                || ProtectedAcl(perUser, true) || ProtectedAcl(perUser, false)
                || !ProtectedAcl(listed, false, true) || ProtectedAcl(listed, true)
                || ProtectedAcl(deleteChild, false, true))
                throw new InvalidOperationException("Deployment permissions fixture failed.");
        }
    }
}
