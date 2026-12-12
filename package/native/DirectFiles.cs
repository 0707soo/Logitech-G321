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
    // All operations run under the package mutex.
    private static bool Install(Dictionary<string, byte[]> files, bool ask)
    {
        var op = OpenInstallation(files, ask);
        bool updated = op.InstallOrUpdate();
        op.RefreshShortcuts(true);
        return updated;
    }

    private static DirectFiles OpenInstallation(Dictionary<string, byte[]> files, bool ask)
    {
        var current = new DirectFiles(files, false, ask);
        if (!RecoveryOnly && HasPreview6Recovery() && current.NeedsKnownRecovery())
        {
            new DirectFiles(ReadPayload(Preview6Resource), true, ask).RecoverKnownInstallation();
            current = new DirectFiles(files, false, ask);
        }
        return current;
    }

    private static void Remove(Dictionary<string, byte[]> files, bool ask)
    {
        var op = OpenInstallation(files, ask);
        op.Restore();
        op.RefreshShortcuts(false);
    }

    private static void RemovePreview6(Dictionary<string, byte[]> files, bool ask)
    {
        new DirectFiles(files, true, ask).Restore();
    }

    internal static void TestFiles()
    {
        DirectFiles.Fixtures();
    }

    private sealed partial class DirectFiles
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
        private readonly string backups, app, direct, dll, pending, active, intent, manifest;
        private readonly bool preview6, ask;

        internal DirectFiles(Dictionary<string, byte[]> payload, bool recoveringPreview6 = false, bool askToForce = false)
        {
            if (!Administrator() || !Environment.Is64BitProcess)
                throw new UnauthorizedAccessException("64비트 관리자 권한으로 다시 실행하세요.");
            if (recoveringPreview6 && (RecoveryOnly || !payload.ContainsKey("BUILD-INFO.txt")))
                throw new InvalidOperationException("preview.6 제거 전용 설치 파일을 확인하세요.");
            preview6 = recoveringPreview6;
            ask = askToForce;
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
            intent = Path.Combine(backups, "Direct-native.upgrade");
        }

        private DirectFiles(Dictionary<string, byte[]> payload, string fixturePath)
        {
            files = payload;
            manifest = Manifest(payload);
            root = state = backups = fixturePath;
            legacy = previous = normal = recovery = fixturePath;
            app = Path.Combine(root, "App");
            direct = Path.Combine(root, "Direct");
            dll = Path.Combine(direct, DllName);
            pending = Path.Combine(root, "fixture.pending");
            active = Path.Combine(root, "fixture.active");
            intent = Path.Combine(root, "fixture.upgrade");
        }

        private static bool HasRecord(string folder)
        {
            return Exists(Path.Combine(folder, "Direct-native.active"))
                || Exists(Path.Combine(folder, "Direct-native.pending"))
                || Exists(Path.Combine(folder, "Direct-native.upgrade"));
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
            if (!RecoveryOnly && !preview6) return selected;
            throw new IOException("다른 버전의 설치 기록이 남아 있습니다. 해당 버전의 제거 도구를 사용하세요.");
        }

        private void CheckClosed(Record record, bool allowClose)
        {
            if (!Exists(app)) return;
            VerifyTree(record, app, false, true);
            CheckInstalledProcesses(app, record.Hashes["g321-control-gui.exe"],
                record.Hashes["g321-control.exe"], allowClose, ask);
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

        internal static void VerifyPath(string path, bool directory, bool restricted, bool readOnlyContainer = false)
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
            internal readonly Dictionary<string, string> Hashes;
            internal readonly string Inventory;

            internal Record(string nonce, Target target, string inventory)
            {
                Guid parsed;
                if (!Guid.TryParseExact(nonce, "N", out parsed) || parsed.ToString("N") != nonce
                    || !Guid.TryParseExact(target.Endpoint, "B", out parsed)
                    || target.Endpoint.Length != 38 || target.Parent.Length > 256
                    || !Regex.IsMatch(target.Parent, @"\AUSB\\VID_046D&PID_0B39&MI_00\\[a-zA-Z0-9&._-]+\z",
                        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant))
                    throw new InvalidDataException("G321 설치 기록의 장치 정보가 잘못되었습니다.");
                Inventory = inventory;
                Hashes = new Dictionary<string, string>(StringComparer.Ordinal);
                string[] entries = inventory.Split('\n');
                int index = 0;
                foreach (string name in PayloadNames)
                {
                    if (name == "BUILD-INFO.txt" && (index >= entries.Length
                        || !entries[index].EndsWith("  " + name, StringComparison.Ordinal))) continue;
                    if (index >= entries.Length || entries[index].Length != 66 + name.Length
                        || !entries[index].EndsWith("  " + name, StringComparison.Ordinal)
                        || !Regex.IsMatch(entries[index].Substring(0, 64), @"\A[0-9a-f]{64}\z"))
                        throw new InvalidDataException("설치 파일 목록 형식이 지원되지 않습니다.");
                    Hashes.Add(name.Replace('/', '\\'), entries[index++].Substring(0, 64));
                }
                if (index + 1 != entries.Length || entries[index] != "")
                    throw new InvalidDataException("설치 파일 목록에 알 수 없는 항목이 있습니다.");
                Id = nonce;
                Device = target;
                Bytes = Encoding.UTF8.GetBytes(PackageId + "\n" + Id + "\n" + target.Endpoint + "\n" + target.Parent + "\n" + inventory);
                Marker = Encoding.ASCII.GetBytes(PackageId + ":" + Id + ":" + PayloadHash(Bytes));
            }

            internal static Record Parse(byte[] bytes, string inventory = null)
            {
                string[] lines = Encoding.UTF8.GetString(bytes).Split('\n');
                if (lines.Length < 5 || lines[0] != PackageId) throw new InvalidDataException("설치 기록 형식 오류입니다.");
                var record = new Record(lines[1], new Target(lines[2], lines[3]),
                    inventory ?? String.Join("\n", lines, 4, lines.Length - 4));
                if (PayloadHash(record.Bytes) != PayloadHash(bytes))
                    throw new InvalidDataException("설치 기록의 내용과 검증값이 일치하지 않습니다.");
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

        private static Dictionary<string, string> Expected(Record record, bool audio)
        {
            var expected = new Dictionary<string, string>(StringComparer.Ordinal);
            expected.Add(Receipt, PayloadHash(record.Marker));
            foreach (var item in record.Hashes)
                if (item.Key != "BUILD-INFO.txt" && (item.Key == DllName) == audio)
                    expected.Add(item.Key, item.Value);
            return expected;
        }

        private static void CheckHash(string path, string hash)
        {
            if (PayloadHash(ReadBounded(path, FileLimit, false)) != hash)
                throw new InvalidDataException("설치 파일의 검증값이 다릅니다: " + path);
        }

        private void Prepare(Record record, bool audio)
        {
            string stage = Stage(record, audio);
            CreateFolder(stage, false, audio);
            if (!audio) CreateFolder(Path.Combine(stage, "preset"), false, false);
            WriteNew(Path.Combine(stage, Receipt), record.Marker, false, audio);
            foreach (var item in Expected(record, audio))
                if (item.Key != Receipt)
                    WriteNew(Path.Combine(stage, item.Key), files[item.Key.Replace('\\', '/')], false, audio);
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

        private static void ValidateEntry(Dictionary<string, string> expected, string folder, string name)
        {
            string data;
            if (!expected.TryGetValue(name, out data))
                throw new InvalidDataException("설치 프로그램이 만든 파일이 아닙니다. 다른 곳에 보관한 후 다시 시도하세요: "
                    + Path.Combine(folder, name));
            CheckHash(Path.Combine(folder, name), data);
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
            DeleteStage(record, audio);
        }

        private void DeleteStage(Record record, bool audio)
        {
            string stage = Stage(record, audio);
            if (!Exists(stage)) return;
            VerifyTree(record, stage, audio, false);
            // Never recursively delete a folder, remove the receipt last, and
            // verify each remaining file again on an interrupted-cleanup retry.
            foreach (var item in Expected(record, audio))
            {
                string path = Path.Combine(stage, item.Key);
                if (item.Key == Receipt || !Exists(path)) continue;
                CheckHash(path, item.Value);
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
                throw new InvalidDataException("설치 기록이 없거나 여러 개입니다. 설치 폴더는 변경하지 않았습니다.");
            Record record = Record.Parse(ReadBounded(registered ? active : pending, RecordLimit, true), RecoveryOnly || preview6 ? manifest : null);
            CheckContent(Archive(record), record.Bytes, true);
            return record;
        }

        internal bool NeedsKnownRecovery()
        {
            return backups == normal && !HasRecord(backups) && Exists(app) && Exists(direct);
        }

        internal void RecoverKnownInstallation()
        {
            RecoverMissingJournal();
        }

        internal bool InstallOrUpdate()
        {
            if (Exists(intent)) ResolveUpgrade(true);
            if (Exists(pending))
            {
                // An earlier removal may have unregistered audio already.
                // Validate the new target before finishing that cleanup.
                FindTarget();
                RestoreRecord(null);
                new DirectFiles(files, false, ask).Deploy();
                return true;
            }
            if (!Exists(active))
            {
                Deploy();
                return false;
            }

            bool registered;
            Record old = Current(out registered);
            CheckPair(old, false);
            CheckPair(old, true);
            VerifyTree(old, app, false, true);
            VerifyTree(old, direct, true, true);
            if (old.Inventory == manifest)
            {
                RequireSameTarget(old.Device, FindTarget());
                CheckOwned(old.Device, CheckedRegistration(old.Device, dll), true);
                return true;
            }
            RequireSameTarget(old.Device, FindTarget());
            CheckOwned(old.Device, CheckedRegistration(old.Device, dll), true);
            CheckClosed(old, true);
            if (Exists(intent + ".abort"))
            {
                CheckContent(intent + ".abort", old.Marker, true);
                File.Delete(intent + ".abort");
            }

            var next = new Record(Guid.NewGuid().ToString("N"), old.Device, manifest);
            string temp = intent + "." + next.Id + ".tmp";
            try
            {
                Prepare(next, false);
                Prepare(next, true);
                WriteNew(Archive(next), next.Bytes, true, false);
                // Durable intent is published only once both new trees and archives exist.
                WriteNew(temp, Encoding.ASCII.GetBytes(old.Id + "\n" + next.Id + "\n"), true, false);
                File.Move(temp, intent);
            }
            catch (Exception error)
            {
                try
                {
                    DeleteStage(next, true);
                    DeleteStage(next, false);
                    if (Exists(temp))
                    {
                        CheckContent(temp, Encoding.ASCII.GetBytes(old.Id + "\n" + next.Id + "\n"), true);
                        File.Delete(temp);
                    }
                    if (Exists(Archive(next)))
                    {
                        CheckContent(Archive(next), next.Bytes, true);
                        File.Delete(Archive(next));
                    }
                }
                catch (Exception cleanup)
                {
                    throw new IOException("기존 설치는 유지했습니다. 새 파일 준비와 임시 파일 정리에 실패했습니다: "
                        + error.Message + " / " + cleanup.Message, error);
                }
                throw;
            }
            ResolveUpgrade(true);
            return true;
        }

        private Record FromArchive(string id)
        {
            Guid parsed;
            if (!Guid.TryParseExact(id, "N", out parsed) || parsed.ToString("N") != id)
                throw new InvalidDataException("업데이트 기록의 식별자가 올바르지 않습니다.");
            var record = Record.Parse(ReadBounded(Path.Combine(backups, "Direct-native-" + id + ".journal"),
                RecordLimit, true));
            if (record.Id != id) throw new InvalidDataException("업데이트용 보관 기록이 일치하지 않습니다.");
            return record;
        }

        // Both cutovers independently have exactly three permitted states.
        // The full ACLs, receipts and hashes are checked before moving either tree.
        private int SwitchState(Record old, Record next, bool audio)
        {
            string installed = audio ? direct : app;
            bool retired = Exists(Stage(old, audio)), incoming = Exists(Stage(next, audio)), present = Exists(installed);
            int phase = SwitchPhase(retired, incoming, present);
            if (retired) VerifyTree(old, Stage(old, audio), audio, true);
            if (incoming) VerifyTree(next, Stage(next, audio), audio, true);
            if (present) VerifyTree(phase == 0 ? old : next, installed, audio, true);
            return phase;
        }

        private static int SwitchPhase(bool retired, bool incoming, bool present)
        {
            if (!retired && incoming && present) return 0;
            if (retired && incoming && !present) return 1;
            if (retired && !incoming && present) return 2;
            throw new InvalidDataException("업데이트 중간 상태가 예상한 형식과 다릅니다.");
        }

        private void SwitchTree(Record old, Record next, bool audio, bool forward)
        {
            string installed = audio ? direct : app;
            int phase = SwitchState(old, next, audio);
            if (forward)
            {
                if (phase == 0) MoveInstalledTree(installed, Stage(old, audio), audio);
                if (phase != 2) Directory.Move(Stage(next, audio), installed);
                VerifyTree(next, installed, audio, true);
            }
            else
            {
                if (phase == 2) MoveInstalledTree(installed, Stage(next, audio), audio);
                if (phase != 0) Directory.Move(Stage(old, audio), installed);
                VerifyTree(old, installed, audio, true);
            }
        }

        private static void MoveInstalledTree(string source, string destination, bool audio)
        {
            try { Directory.Move(source, destination); }
            catch (IOException error)
            {
                int code = error.HResult & 0xffff;
                if (audio && (code == 32 || code == 33)) throw new PendingApoDelete(error);
                throw;
            }
        }

        private void ResolveUpgrade(bool forward)
        {
            if (RecoveryOnly || preview6 || !Exists(active) || Exists(pending))
                throw new InvalidDataException("업데이트 중 올바른 설치 기록을 찾지 못했습니다.");
            string[] ids = Encoding.ASCII.GetString(ReadBounded(intent, 66, true)).Split('\n');
            if (ids.Length != 3 || ids[0] == ids[1] || ids[2] != "")
                throw new InvalidDataException("업데이트 기록이 올바르지 않습니다.");
            Record old = FromArchive(ids[0]), next = FromArchive(ids[1]);
            RequireSameTarget(old.Device, next.Device);
            byte[] current = ReadBounded(active, RecordLimit, true);
            bool committed = PayloadHash(current) == PayloadHash(next.Bytes);
            forward = forward && next.Inventory == manifest;
            string abort = intent + ".abort";
            if (Exists(abort))
            {
                CheckContent(abort, old.Marker, true);
                if (committed) throw new InvalidDataException("업데이트 완료 기록과 취소 기록이 충돌합니다.");
                forward = false;
            }
            if (!committed)
            {
                CheckContent(active, old.Bytes, true);
                if (Exists(abort))
                {
                    VerifyTree(old, app, false, true);
                    VerifyTree(old, direct, true, true);
                    if (Exists(Stage(old, false)) || Exists(Stage(old, true)))
                        throw new InvalidDataException("취소된 업데이트에 이전 파일이 중복되어 있습니다.");
                    DeleteStage(next, true);
                    DeleteStage(next, false);
                    // Either sidecar alone is safe: a fixed abort sidecar is
                    // retired by the next transaction before staging any data.
                    File.Delete(intent);
                    File.Delete(abort);
                    return;
                }

                int appPhase = SwitchState(old, next, false);
                SwitchState(old, next, true);
                if (forward)
                {
                    RequireSameTarget(old.Device, FindTarget());
                }
                else RequireUsbParent(old.Device, true);
                CheckOwned(old.Device, CheckedRegistration(old.Device, dll), true);
                if (appPhase != 1) CheckClosed(appPhase == 0 ? old : next, true);
                SwitchTree(old, next, true, forward);
                if (appPhase != 1) CheckClosed(appPhase == 0 ? old : next, false);
                SwitchTree(old, next, false, forward);

                if (!forward)
                {
                    WriteNew(abort, old.Marker, true, false);
                    DeleteStage(next, true);
                    DeleteStage(next, false);
                    File.Delete(intent);
                    File.Delete(abort);
                    return;
                }
                RequireSameTarget(old.Device, FindTarget());
                CheckOwned(old.Device, CheckedRegistration(old.Device, dll), true);
                CheckContent(active, old.Bytes, true);
                string commit = intent + "." + Guid.NewGuid().ToString("N") + ".commit";
                WriteNew(commit, next.Bytes, true, false);
                File.Replace(commit, active, null);
                CheckContent(active, next.Bytes, true);
            }

            if (Exists(Stage(next, true)) || Exists(Stage(next, false)))
                throw new InvalidDataException("업데이트 후 새 설치 파일이 중복되어 있습니다.");
            VerifyTree(next, app, false, true);
            VerifyTree(next, direct, true, true);
            DeleteStage(old, true);
            DeleteStage(old, false);
            File.Delete(intent);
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
                CheckClosed(record, false);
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
            CheckClosed(record, true);
            if (JournalFolder() != state || HasRecord(state) || Exists(Stage(record, true)) || Exists(Stage(record, false)))
                throw new InvalidDataException("다른 설치 작업 또는 임시 파일이 남아 있습니다.");
            if (!Exists(state)) CreateFolder(state, true, false);
            PublishJournal(record, true);
            return record.Id;
        }

        internal void Restore()
        {
            if (Exists(intent)) ResolveUpgrade(false);
            string recovered = (RecoveryOnly || preview6) && backups == state && !HasRecord(state)
                ? RecoverMissingJournal() : null;
            if (recovered == null && !HasRecord(backups))
            {
                if (Exists(app) || Exists(direct))
                    throw new InvalidDataException("설치 파일의 소유 기록을 확인할 수 없어 그대로 두었습니다.");
                return;
            }
            RestoreRecord(recovered);
        }

        private void RestoreRecord(string transaction)
        {
            bool registered;
            Record record = Current(out registered);
            if (transaction != null && transaction != record.Id)
                throw new InvalidDataException("설치 기록이 작업 중 변경되었습니다.");
            CheckPair(record, true);
            CheckPair(record, false);
            if (registered)
            {
                bool isPreview6 = preview6 || (HasPreview6Recovery()
                    && record.Inventory == Manifest(ReadPayload(Preview6Resource)));
                if (isPreview6)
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
                RequireUsbParent(record.Device, true);
                CheckOwned(record.Device, CheckedRegistration(record.Device, dll), false);
                CheckClosed(record, true);
                if (Exists(intent + ".abort"))
                {
                    CheckContent(intent + ".abort", record.Marker, true);
                    File.Delete(intent + ".abort");
                }
                Unregister(record.Device, dll);
                CheckContent(active, record.Bytes, true);
                File.Move(active, pending);
            }
            else CheckClosed(record, true);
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
            Record read = Record.Parse(original.Bytes);
            if (read.Inventory != inventory || read.Hashes.Count != PayloadNames.Length)
                throw new InvalidOperationException("Version-independent inventory fixture failed.");
            Reject(delegate { Record.Parse(new UTF8Encoding(false).GetBytes(
                Encoding.UTF8.GetString(original.Bytes).Replace("preset/Default.json", "preset/../test.json"))); });
            Reject(delegate { Record.Parse(new UTF8Encoding(false).GetBytes(
                Encoding.UTF8.GetString(original.Bytes) + read.Hashes[DllName] + "  " + DllName + "\n")); });
            for (int state = 0; state < 8; state++)
            {
                bool r = (state & 4) != 0, n = (state & 2) != 0, l = (state & 1) != 0;
                int phase = state == 3 ? 0 : state == 6 ? 1 : state == 5 ? 2 : -1;
                if (phase < 0) Reject(delegate { SwitchPhase(r, n, l); });
                else if (SwitchPhase(r, n, l) != phase)
                    throw new InvalidOperationException("Interrupted update fixture failed.");
            }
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
            sample[DllName] = Encoding.ASCII.GetBytes(DllName);
            Reject(delegate { new Record("../other", device, inventory); });
            byte[] changed = (byte[])original.Bytes.Clone();
            changed[changed.Length - 1] ^= 1;
            Reject(delegate { Record.Parse(changed, inventory); });
            if (Administrator()) TestSwitchOnDisk(sample, device);
            Shortcut.Fixtures();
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
        private static void TestSwitchOnDisk(Dictionary<string, byte[]> payload, Target device)
        {
            string root = Path.Combine(Path.GetTempPath(), "G321-Upgrader-Fixture-" + Guid.NewGuid().ToString("N"));
            CreateFolder(root, true, false);
            var oldOp = new DirectFiles(payload, root);
            var old = new Record(Guid.NewGuid().ToString("N"), device, oldOp.manifest);
            var newFiles = new Dictionary<string, byte[]>(payload, StringComparer.Ordinal);
            newFiles["g321-control-gui.exe"] = Encoding.ASCII.GetBytes("new application fixture");
            var op = new DirectFiles(newFiles, root);
            var next = new Record(Guid.NewGuid().ToString("N"), device, op.manifest);
            try
            {
                foreach (bool audio in new[] { false, true })
                {
                    string installed = audio ? op.direct : op.app;
                    oldOp.Prepare(old, audio);
                    Directory.Move(op.Stage(old, audio), installed);
                    op.Prepare(next, audio);
                    // Simulate interruption after the old directory moves.
                    Directory.Move(installed, op.Stage(old, audio));
                    if (op.SwitchState(old, next, audio) != 1)
                        throw new InvalidOperationException("Missing installed tree was not resumable.");
                    op.SwitchTree(old, next, audio, true);
                    op.SwitchTree(old, next, audio, false);
                    op.VerifyTree(old, installed, audio, true);
                    op.SwitchTree(old, next, audio, true);
                    op.DeleteStage(old, audio);
                    op.VerifyTree(next, installed, audio, true);
                    WriteNew(op.active, old.Bytes, true, false);
                    WriteNew(op.pending, next.Bytes, true, false);
                    File.Replace(op.pending, op.active, null);
                    CheckContent(op.active, next.Bytes, true);
                    File.Delete(op.active);
                }
                Console.WriteLine("PASS: isolated update tree cutover, interrupted resume and rollback, journal replacement.");
            }
            finally
            {
                // Only this exclusively-created synthetic directory, never Program Files.
                Directory.Delete(root, true);
            }
        }
    }
}
