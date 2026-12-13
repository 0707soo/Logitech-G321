using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Runtime.InteropServices.ComTypes;
using System.Security.AccessControl;
using System.Text;
using Microsoft.Win32.SafeHandles;

internal static partial class Setup
{
    private sealed partial class DirectFiles
    {
        // Both shell locations are machine-wide: a different account may have
        // approved UAC. Never use the elevated account's personal desktop.
        internal void RefreshShortcuts(bool install)
        {
            foreach (bool desktop in new[] { false, true })
            {
                string label = desktop ? "바탕 화면" : "시작 메뉴";
                try
                {
                    if (!install && !Exists(root)) continue;
                    VerifyPath(root, true, false);
                    if (install)
                    {
                        VerifyPath(app, true, false);
                        CheckHash(Path.Combine(app, Shortcut.Gui), PayloadHash(files[Shortcut.Gui]));
                    }
                    var kind = desktop ? Environment.SpecialFolder.CommonDesktopDirectory
                        : Environment.SpecialFolder.CommonPrograms;
                    string folder = Environment.GetFolderPath(kind, Environment.SpecialFolderOption.DoNotVerify);
                    Shortcut.WithDestination(folder, delegate(SafeFileHandle destination) {
                        Shortcut.Sync(root, folder, destination, desktop, install);
                    });
                    if (install) Console.WriteLine(label + ": G321 Control 바로 가기를 확인했습니다.");
                }
                catch (Exception error)
                {
                    // Optional shell integration is outside the committed app/APO transaction.
                    Console.Error.WriteLine(label + " 바로 가기 " + (install ? "추가" : "정리")
                        + "를 건너뛰었습니다. " + error.Message);
                }
            }
        }

        private static class Shortcut
        {
            internal const string Gui = "g321-control-gui.exe";
            private const string Name = "G321 Control.lnk";
            private const int MaxLink = 65536;
            private const uint OpenReparse = 0x00200000, BackupSemantics = 0x02000000;
            private const uint Read = 0x80000000, Delete = 0x00010000;

            [StructLayout(LayoutKind.Sequential)]
            private struct Information
            {
                public uint Attributes, CreatedLow, CreatedHigh, AccessLow, AccessHigh;
                public uint WrittenLow, WrittenHigh, Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
            }

            [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
            private static extern SafeFileHandle CreateFile(string path, uint access, FileShare sharing,
                IntPtr security, FileMode mode, uint flags, IntPtr template);
            [DllImport("kernel32.dll", SetLastError = true)]
            private static extern bool GetFileInformationByHandle(SafeFileHandle handle, out Information info);
            [DllImport("kernel32.dll", SetLastError = true)]
            private static extern bool SetFileInformationByHandle(SafeFileHandle handle, int kind, ref byte data, int length);

            [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
            private struct RenameInfo
            {
                public uint Flags;
                public IntPtr RootDirectory;
                public uint FileNameLength;
                [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 24)]
                public string FileName;
            }

            [StructLayout(LayoutKind.Sequential)]
            private struct IoStatus
            {
                public IntPtr Status, Information;
            }

            [DllImport("ntdll.dll")]
            private static extern int NtSetInformationFile(SafeFileHandle handle, out IoStatus status,
                ref RenameInfo info, int length, int kind);

            [DllImport("ntdll.dll")]
            private static extern int RtlNtStatusToDosError(int status);

            private static void Publish(string stage, SafeFileHandle destination)
            {
                // FILE_RENAME_INFORMATION (10): the Win32 wrapper can reject
                // a relative RootDirectory. Use the pinned handle directly.
                // No replacement, path traversal or cross-volume copy.
                using (var file = CreateFile(stage, Delete, FileShare.Read,
                    IntPtr.Zero, FileMode.Open, OpenReparse, IntPtr.Zero))
                {
                    Inspect(file);
                    var move = new RenameInfo {
                        Flags = 0, RootDirectory = destination.DangerousGetHandle(),
                        FileNameLength = (uint)Name.Length * 2, FileName = Name
                    };
                    IoStatus result;
                    int status = NtSetInformationFile(file, out result, ref move, Marshal.SizeOf(move), 10);
                    GC.KeepAlive(destination);
                    if (status != 0) throw new Win32Exception(RtlNtStatusToDosError(status));
                }
            }

            private static Information Inspect(SafeFileHandle handle)
            {
                Information info;
                if (handle.IsInvalid || !GetFileInformationByHandle(handle, out info))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                if ((info.Attributes & (uint)FileAttributes.ReparsePoint) != 0)
                    throw new IOException("연결된 폴더나 파일은 변경하지 않습니다.");
                return info;
            }

            // The public desktop and Start menu can allow DELETE_CHILD;
            // ProgramData can grant create-child and attribute rights. Pin
            // every ancestor against writes and renames. The leaf permits
            // write-sharing for the rename, but its ACL must deny non-admin
            // creation and metadata writes. Never relax checks on app files,
            // receipts or links.
            private static void Pin(string folder, bool leaf, Action<SafeFileHandle> action)
            {
                using (var handle = CreateFile(folder, 0xA1, leaf ? FileShare.Read | FileShare.Write : FileShare.Read,
                    IntPtr.Zero, FileMode.Open, BackupSemantics | OpenReparse, IntPtr.Zero))
                {
                    if ((Inspect(handle).Attributes & (uint)FileAttributes.Directory) == 0)
                        throw new IOException("바로 가기 폴더를 확인하세요.");
                    var acl = Directory.GetAccessControl(folder, AccessControlSections.Owner | AccessControlSections.Access);
                    var sd = new RawSecurityDescriptor(acl.GetSecurityDescriptorBinaryForm(), 0);
                    if (!Trusted(sd.Owner) || sd.DiscretionaryAcl == null)
                        throw new UnauthorizedAccessException("공용 폴더의 소유자 또는 권한을 확인하세요.");
                    foreach (GenericAce ace in sd.DiscretionaryAcl)
                    {
                        if ((ace.AceFlags & AceFlags.InheritOnly) != 0 || ace.AceType == AceType.AccessDenied) continue;
                        var grant = ace as CommonAce;
                        if (grant == null || ace.AceType != AceType.AccessAllowed
                            || (!Trusted(grant.SecurityIdentifier)
                                && (grant.AccessMask & (leaf ? 0x500C0116 : 0x500C0000)) != 0))
                            throw new UnauthorizedAccessException("공용 폴더의 쓰기 권한을 확인하세요.");
                    }
                    action(handle);
                }
            }

            private static void PinChain(DirectoryInfo dir, bool leaf, Action<SafeFileHandle> action)
            {
                if (dir.Parent == null) Pin(dir.FullName, leaf, action);
                else PinChain(dir.Parent, false, delegate { Pin(dir.FullName, leaf, action); });
            }

            internal static void WithDestination(string folder, Action<SafeFileHandle> action)
            {
                if (String.IsNullOrEmpty(folder) || folder.Length < 4 || folder[1] != ':' || folder[2] != '\\'
                    || Path.GetFullPath(folder) != folder || new DriveInfo(folder.Substring(0, 3)).DriveType != DriveType.Fixed)
                    throw new IOException("공용 바로 가기 경로를 확인할 수 없습니다.");
                PinChain(new DirectoryInfo(folder), true, action);
            }

            // Only a receipt in the protected installation root can prove
            // ownership. Never resolve, parse or launch a pre-existing .lnk.
            private static string Identify(string path, string prefix, string expected, bool remove)
            {
                using (var handle = CreateFile(path, Read | (remove ? Delete : 0), FileShare.Read,
                    IntPtr.Zero, FileMode.Open, OpenReparse, IntPtr.Zero))
                {
                    Information info = Inspect(handle);
                    VerifyPath(path, false, false);
                    if (info.Links != 1 || info.SizeHigh != 0 || info.SizeLow == 0 || info.SizeLow > MaxLink)
                        throw new InvalidDataException("바로 가기 파일을 확인할 수 없습니다.");
                    string id = prefix + info.Volume.ToString("x8") + info.IndexHigh.ToString("x8")
                        + info.IndexLow.ToString("x8") + ":";
                    if (expected != null && !expected.StartsWith(id, StringComparison.Ordinal)) throw Conflict();
                    using (var stream = new FileStream(handle, FileAccess.Read))
                    using (var reader = new BinaryReader(stream))
                    {
                        byte[] bytes = reader.ReadBytes((int)info.SizeLow);
                        if (bytes.Length != info.SizeLow) throw new EndOfStreamException(path);
                        string actual = id + PayloadHash(bytes);
                        if (expected != null && actual != expected) throw Conflict();
                        if (remove)
                        {
                            // FileDispositionInfo: delete only the exact object
                            // still held with no sharing for writes or renames.
                            byte yes = 1;
                            if (expected == null) throw Conflict();
                            if (!SetFileInformationByHandle(handle, 4, ref yes, 1))
                                throw new Win32Exception(Marshal.GetLastWin32Error());
                        }
                        return actual;
                    }
                }
            }

            private static IOException Conflict()
            {
                return new IOException("같은 이름의 파일이 있거나 바로 가기가 변경되어 그대로 두었습니다.");
            }

            private static string Prefix(string path, string target, bool audio)
            {
                return (audio ? "G321-Control-Link-2:" : "G321-Control-Link-1:")
                    + PayloadHash(Encoding.Unicode.GetBytes(path + "\0" + target)) + ":";
            }

            internal static void Sync(string root, string folder, SafeFileHandle destination, bool desktop, bool install)
            {
                string target = Path.Combine(root, "App", Gui);
                string link = Path.Combine(folder, Name);
                string receipt = Path.Combine(root, desktop ? "Shortcut-Desktop.v1" : "Shortcut-Start.v1");
                string legacy = Prefix(link, target, false);
                string audio = Prefix(link, target, true);
                string proofOnDisk = null;
                string prefix = legacy;
                if (Exists(receipt))
                {
                    proofOnDisk = Encoding.ASCII.GetString(ReadBounded(receipt, 256, true));
                    if (proofOnDisk.StartsWith(audio, StringComparison.Ordinal)) prefix = audio;
                    if (!proofOnDisk.StartsWith(prefix, StringComparison.Ordinal)
                        || !System.Text.RegularExpressions.Regex.IsMatch(proofOnDisk.Substring(prefix.Length),
                            @"\A[0-9a-f]{24}:[0-9a-f]{64}\z")) throw Conflict();
                }
                bool upgrade = Exists(link);
                if (upgrade)
                {
                    if (proofOnDisk == null) throw Conflict();
                    Identify(link, prefix, proofOnDisk, !install);
                    if (install && prefix == audio) return;
                }
                if (!install)
                {
                    if (proofOnDisk != null) File.Delete(receipt);
                    return;
                }

                int index;
                string icon = AudioIcon(out index);
                if (upgrade && icon == null) return;
                string next = icon == null ? legacy : audio;
                string stage = Path.Combine(root, "Shortcut-" + Guid.NewGuid().ToString("N") + ".tmp");
                WriteNew(stage, Render(target, icon, index), false, false);
                try
                {
                    string proof = Identify(stage, next, null, false);
                    // Upgrade a preview.11 link only after staging the new one.
                    // Recheck ownership on the delete handle. Publish never replaces
                    // a file that appears in the meantime.
                    if (upgrade) Identify(link, legacy, proofOnDisk, true);
                    if (proofOnDisk != null) File.Delete(receipt);
                    WriteNew(receipt, Encoding.ASCII.GetBytes(proof), true, false);
                    Publish(stage, destination);
                    Identify(link, next, proof, false);
                }
                finally { if (Exists(stage)) File.Delete(stage); }
            }

            [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
            private static extern uint ExtractIconEx(string file, int index, out IntPtr large, out IntPtr small, uint count);
            [DllImport("user32.dll")]
            private static extern bool DestroyIcon(IntPtr icon);

            // Same local Windows Sound icon and headphones fallback as the
            // dialog. The shortcut references the OS resource, never a copy.
            private static string AudioIcon(out int index)
            {
                foreach (int id in new[] { 0, -3011 })
                {
                    string file = Path.Combine(Environment.SystemDirectory, id == 0 ? "mmsys.cpl" : "mmres.dll");
                    IntPtr large, small;
                    ExtractIconEx(file, id, out large, out small, 1);
                    if (large != IntPtr.Zero) DestroyIcon(large);
                    if (small != IntPtr.Zero) DestroyIcon(small);
                    if (large != IntPtr.Zero && small != IntPtr.Zero)
                    {
                        index = id;
                        return file;
                    }
                }
                index = 0;
                return null;
            }

            [ComImport, Guid("000214F9-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IShellLinkW
            {
                void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int max, IntPtr find, int flags);
                void GetIDList(); void SetIDList(); void GetDescription();
                void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string text);
                void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder path, int max);
                void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string path);
                void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder args, int max);
                void SetArguments(); void GetHotkey(); void SetHotkey(); void GetShowCmd(); void SetShowCmd();
                void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder file, int max, out int index);
                void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string file, int index);
                void SetRelativePath(); void Resolve();
                void SetPath([MarshalAs(UnmanagedType.LPWStr)] string path);
            }

            [ComImport, Guid("00000109-0000-0000-C000-000000000046"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
            private interface IPersistStream
            {
                void GetClassID(); void IsDirty(); void Load(IStream stream);
                void Save(IStream stream, [MarshalAs(UnmanagedType.Bool)] bool clearDirty);
            }

            [DllImport("ole32.dll", PreserveSig = false)]
            private static extern void CreateStreamOnHGlobal(IntPtr memory, bool deleteOnRelease, out IStream stream);

            private static IShellLinkW NewLink()
            {
                var clsid = new Guid("00021401-0000-0000-C000-000000000046");
                return (IShellLinkW)Activator.CreateInstance(Type.GetTypeFromCLSID(clsid, true));
            }

            private static byte[] Render(string target, string icon, int index)
            {
                IShellLinkW link = NewLink();
                IStream stream = null;
                try
                {
                    link.SetPath(target);
                    link.SetWorkingDirectory(Path.GetDirectoryName(target));
                    link.SetDescription("G321 Control");
                    if (icon != null) link.SetIconLocation(icon, index);
                    CreateStreamOnHGlobal(IntPtr.Zero, true, out stream);
                    ((IPersistStream)link).Save(stream, true);
                    System.Runtime.InteropServices.ComTypes.STATSTG stat;
                    stream.Stat(out stat, 1);
                    if (stat.cbSize < 76 || stat.cbSize > MaxLink) throw new InvalidDataException("바로 가기 크기 오류");
                    byte[] bytes = new byte[stat.cbSize];
                    stream.Seek(0, 0, IntPtr.Zero);
                    stream.Read(bytes, bytes.Length, IntPtr.Zero);
                    // Default ShellLink flags: no command-line arguments and no RunAs.
                    if ((BitConverter.ToUInt32(bytes, 20) & 0x2020) != 0)
                        throw new InvalidDataException("일반 실행용 바로 가기를 만들지 못했습니다.");
                    return bytes;
                }
                finally
                {
                    if (stream != null) Marshal.FinalReleaseComObject(stream);
                    Marshal.FinalReleaseComObject(link);
                }
            }

            private static void CheckFixture(string path, string target)
            {
                IShellLinkW check = NewLink();
                try
                {
                    // This is exclusively the newly created synthetic fixture.
                    ((IPersistFile)check).Load(path, 0);
                    var actual = new StringBuilder(512);
                    var directory = new StringBuilder(512);
                    var args = new StringBuilder(512);
                    check.GetPath(actual, actual.Capacity, IntPtr.Zero, 0);
                    check.GetWorkingDirectory(directory, directory.Capacity);
                    check.GetArguments(args, args.Capacity);
                    int actualIndex, expectedIndex;
                    string expected = AudioIcon(out expectedIndex);
                    var actualIcon = new StringBuilder(512);
                    check.GetIconLocation(actualIcon, actualIcon.Capacity, out actualIndex);
                    if (expected != null && (actualIndex != expectedIndex
                        || !String.Equals(actualIcon.ToString(), expected, StringComparison.OrdinalIgnoreCase)))
                        throw new InvalidOperationException("Windows Sound icon fixture failed.");
                    if (!String.Equals(actual.ToString(), target, StringComparison.OrdinalIgnoreCase)
                        || !String.Equals(directory.ToString(), Path.GetDirectoryName(target), StringComparison.OrdinalIgnoreCase)
                        || args.Length != 0) throw new InvalidOperationException("Shortcut target fixture failed.");
                }
                finally { Marshal.FinalReleaseComObject(check); }
            }

            internal static void Fixtures()
            {
                if (!Administrator()) return;
                string root = Path.Combine(Path.GetTempPath(), "G321-Links-Fixture-" + Guid.NewGuid().ToString("N"));
                CreateFolder(root, true, false);
                try
                {
                    string target = Path.Combine(root, "App", Gui);
                    CreateFolder(Path.GetDirectoryName(target), false, false);
                    WriteNew(target, new byte[] { 1, 2, 3 }, false, false);
                    foreach (bool desktop in new[] { false, true })
                    {
                        string folder = Path.Combine(root, desktop ? "Desktop" : "Start Menu");
                        CreateFolder(folder, false, false);
                        string path = Path.Combine(folder, Name);
                        string note = Path.Combine(root, desktop ? "Shortcut-Desktop.v1" : "Shortcut-Start.v1");
                        Pin(folder, true, delegate(SafeFileHandle destination) {
                            // A preview.11 receipt authorizes migration only if
                            // the original file ID and all bytes still match.
                            string prefix = Prefix(path, target, false);
                            WriteNew(path, Render(target, null, 0), false, false);
                            string proof = Identify(path, prefix, null, false);
                            WriteNew(note, Encoding.ASCII.GetBytes(proof), true, false);
                            File.AppendAllText(path, "edited");
                            Refuse(delegate { Sync(root, folder, destination, desktop, true); });
                            File.Delete(path);
                            File.Delete(note);
                            WriteNew(path, Render(target, null, 0), false, false);
                            proof = Identify(path, prefix, null, false);
                            WriteNew(note, Encoding.ASCII.GetBytes(proof), true, false);
                            Sync(root, folder, destination, desktop, true);
                            CheckFixture(path, target);
                            byte[] original = File.ReadAllBytes(path);
                            Sync(root, folder, destination, desktop, true);
                            CheckContent(path, original, false);
                            File.Delete(path);
                            Sync(root, folder, destination, desktop, true);
                            CheckFixture(path, target);
                            Sync(root, folder, destination, desktop, false);
                            if (Exists(path) || Exists(note)) throw new InvalidOperationException("Shortcut removal failed.");

                            // Do not adopt even a correct-looking link with no proof.
                            WriteNew(path, original, false, false);
                            Refuse(delegate { Sync(root, folder, destination, desktop, true); });
                            Refuse(delegate { Sync(root, folder, destination, desktop, false); });
                            CheckContent(path, original, false);
                            File.Delete(path);
                            Sync(root, folder, destination, desktop, true);
                            byte[] valid = File.ReadAllBytes(path);
                            File.AppendAllText(path, "edited");
                            Refuse(delegate { Sync(root, folder, destination, desktop, false); });
                            if (!Exists(path)) throw new InvalidOperationException("Edited link was removed.");
                            File.Move(path, path + ".moved");
                            WriteNew(path, valid, false, false);
                            Refuse(delegate { Sync(root, folder, destination, desktop, false); });
                            CheckContent(path, valid, false);
                        });
                    }
                    Console.WriteLine("PASS: isolated Start and desktop ShellLink creation, icon migration, target, repair, removal and collisions.");
                }
                finally { Directory.Delete(root, true); }
            }

            private static void Refuse(Action operation)
            {
                try { operation(); }
                catch (IOException) { return; }
                throw new InvalidOperationException("Unowned shortcut was accepted.");
            }
        }
    }
}
