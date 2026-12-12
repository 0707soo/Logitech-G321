using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using Microsoft.Win32;
using Microsoft.Win32.SafeHandles;

internal static partial class Setup
{
    private const string UsbPrefix = @"USB\VID_046D&PID_0B39&MI_00\";
    private const string RenderPrefix = @"SWD\MMDEVAPI\{0.0.0.00000000}.";
    private const string AudioPath = @"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\";
    private const string ParentProperty = "{B3F8FA53-0004-438E-9003-51A46E139BFC},2";
    private const string ClassRoot = @"SOFTWARE\Classes\CLSID\";
    private const string EngineRoot = @"SOFTWARE\Classes\AudioEngine\AudioProcessingObjects\";
    private const string DirectClass = "{D22C0B6A-CBAA-4E95-AB97-1132A464B491}";
    private const string ComponentClass = "{397317F1-6AF3-4D20-86E7-D52903C60B1A}";
    private const string OwnerName = "G321DirectEndpoint";
    private const string ProtocolName = "G321DirectSettingsVersion";
    private const string SettingsName = "G321DirectSettings";
    private const int MaxSettingsBytes = 16384; // UTF-16LE, including the final NUL.
    private const string Effects = "{D04E05A6-594B-4FB6-A80D-01AF5EED7D1D},";
    private const string Modes = "{D3993A3F-99C2-4402-B5EC-A92A0367664B},";
    private const string DefaultMode = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
    private const string Disabled = "{1DA5D803-D492-4EDD-8C23-E0C0FFEE7F0E},5";
    private const string Headphone = "{DFF21CE2-F70F-11D0-B917-00A0C9223196}";
    private const StringComparison IgnoreCase = StringComparison.OrdinalIgnoreCase;

    internal sealed class Target
    {
        internal readonly string Endpoint, Parent;

        internal Target(string endpoint, string parent)
        {
            Guid id;
            if (!Guid.TryParseExact(endpoint, "B", out id) || id == Guid.Empty ||
                !String.Equals(id.ToString("B"), endpoint, IgnoreCase) ||
                parent == null || parent.Length >= 200 || !parent.StartsWith(UsbPrefix, IgnoreCase) ||
                !Regex.IsMatch(parent.Substring(UsbPrefix.Length), @"\A[A-Za-z0-9&._-]+\z"))
                throw new InvalidOperationException("G321 USB 재생 장치 식별자가 올바르지 않습니다.");
            Endpoint = id.ToString("B");
            Parent = parent;
        }

        internal string Path { get { return AudioPath + @"Render\" + Endpoint; } }
        internal string FxPath { get { return Path + @"\FxProperties"; } }
    }

    private static class NativeDevice
    {
        private const string EndpointClass = "{C166523C-FE0C-4A94-A586-F1A80CFBBF3E}";
        private const uint ClassPresent = 0x200 | 0x100;
        private const uint BufferSmall = 0x1a;
        private const uint Started = 8, HasProblem = 0x400;

        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern uint CM_Get_Device_ID_List_SizeW(out uint count, string filter, uint flags);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern uint CM_Get_Device_ID_ListW(string filter, [Out] char[] list, uint length, uint flags);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern uint CM_Locate_DevNodeW(out uint device, string instance, uint flags);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", ExactSpelling = true)]
        private static extern uint CM_Get_Parent(out uint parent, uint child, uint flags);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern uint CM_Get_Device_IDW(uint device, StringBuilder buffer, uint count, uint flags);
        [DefaultDllImportSearchPaths(DllImportSearchPath.System32)]
        [DllImport("cfgmgr32.dll", ExactSpelling = true)]
        private static extern uint CM_Get_DevNode_Status(out uint status, out uint problem, uint device, uint flags);

        private static void RequireSuccess(uint result)
        {
            if (result != 0)
                throw new InvalidOperationException("Windows 장치 정보를 확인할 수 없습니다. CONFIGRET: " + result);
        }

        private static string[] PresentEndpoints()
        {
            for (int retry = 0; retry < 3; retry++)
            {
                uint count;
                RequireSuccess(CM_Get_Device_ID_List_SizeW(out count, EndpointClass, ClassPresent));
                if (count == 0 || count > 1024 * 1024) break;
                char[] buffer = new char[count];
                uint result = CM_Get_Device_ID_ListW(EndpointClass, buffer, count, ClassPresent);
                if (result == BufferSmall) continue;
                RequireSuccess(result);
                return new string(buffer).Split(new[] { '\0' }, StringSplitOptions.RemoveEmptyEntries);
            }
            throw new InvalidOperationException("재생 장치 목록이 변경되었습니다. 다시 시도하세요.");
        }

        internal static Target SingleRender()
        {
            Target found = null;
            foreach (string instance in PresentEndpoints())
            {
                if (!instance.StartsWith(RenderPrefix, IgnoreCase)) continue;
                uint child, parent, status, problem;
                RequireSuccess(CM_Locate_DevNodeW(out child, instance, 0));
                RequireSuccess(CM_Get_Parent(out parent, child, 0));
                var id = new StringBuilder(200);
                RequireSuccess(CM_Get_Device_IDW(parent, id, (uint)id.Capacity, 0));
                string usb = id.ToString();
                if (!usb.StartsWith(UsbPrefix, IgnoreCase)) continue;
                RequireSuccess(CM_Get_DevNode_Status(out status, out problem, parent, 0));
                if ((status & (Started | HasProblem)) != Started)
                    throw new InvalidOperationException("G321 USB 수신기를 사용할 수 없습니다.");
                if (found != null) throw new InvalidOperationException("G321 USB 수신기를 한 대만 연결하세요.");
                found = new Target(instance.Substring(RenderPrefix.Length), usb);
            }
            if (found == null)
                throw new InvalidOperationException("G321 LIGHTSPEED USB 수신기를 연결하고 헤드폰 재생 장치를 활성화하세요.");
            return found;
        }
    }

    // Distinguish absent keys from inaccessible keys. Never create an endpoint key or
    // silently open an existing COM class for writing during a fresh installation.
    private static class MachineKeys
    {
        private static readonly IntPtr LocalMachine = new IntPtr(unchecked((int)0x80000002));
        private const int View64 = 0x100;
        internal const int Query = 1, Set = 2, Create = 4, Enumerate = 8;

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int RegOpenKeyExW(IntPtr root, string path, int options, int access,
            out SafeRegistryHandle result);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int RegCreateKeyExW(SafeRegistryHandle root, string leaf, int reserved,
            IntPtr keyClass, int options, int access, IntPtr security, out SafeRegistryHandle result,
            out int disposition);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int RegDeleteKeyExW(IntPtr root, string path, int view, int reserved);

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
        private static extern int RegQueryValueExW(SafeRegistryHandle key, string name, IntPtr reserved,
            out uint type, [Out] byte[] data, ref uint size);

        internal static bool ValidSettings(RegistryKey key)
        {
            // RegistryKey.GetValue can allocate the entire value and silently repair
            // missing terminators. Check the exact wire format in one bounded read.
            byte[] data = new byte[MaxSettingsBytes];
            uint size = (uint)data.Length, type;
            int result = RegQueryValueExW(key.Handle, SettingsName, IntPtr.Zero, out type, data, ref size);
            if (result == 234) return false; // ERROR_MORE_DATA
            if (result != 0) throw new Win32Exception(result);
            return ValidSettingsFrame(type, data, size);
        }

        internal static RegistryKey Open(string path, int access = Query | Enumerate, bool required = false)
        {
            if (!Environment.Is64BitProcess) throw new PlatformNotSupportedException("x64 설치 프로그램이 필요합니다.");
            SafeRegistryHandle handle;
            int result = RegOpenKeyExW(LocalMachine, path, 0, access | View64, out handle);
            if (result == 2 && !required) return null;
            if (result != 0) throw new Win32Exception(result);
            return RegistryKey.FromHandle(handle, RegistryView.Registry64);
        }

        internal static RegistryKey Fresh(string path)
        {
            int index = path.LastIndexOf('\\');
            using (RegistryKey parent = Open(path.Substring(0, index), Create, true))
            {
                SafeRegistryHandle handle;
                int disposition;
                int result = RegCreateKeyExW(parent.Handle, path.Substring(index + 1), 0,
                    IntPtr.Zero, 0, Query | Set | Enumerate | View64, IntPtr.Zero, out handle, out disposition);
                if (result != 0) throw new Win32Exception(result);
                if (disposition != 1)
                {
                    handle.Dispose();
                    throw new InvalidOperationException("다른 등록이 감지되어 작업을 중단했습니다.");
                }
                return RegistryKey.FromHandle(handle, RegistryView.Registry64);
            }
        }

        internal static void DeleteSection(RegSection section)
        {
            // Keep the marker intact until the class key itself is deleted. A failed
            // delete can then be retried without treating an unmarked key as ours.
            using (RegistryKey key = Open(section.Path))
            {
                if (key == null) return;
                var values = RegistryValues(key, section);
                ValidateSection(section, values, key.GetSubKeyNames(), false);
                // The endpoint and version stay together until the class is gone.
                // An interrupted install may have written only the endpoint.
                int retained = section.IsOwner ? (values.ContainsKey(ProtocolName) ? 2 : 1) : 0;
                if (section.Shared || key.SubKeyCount != 0 || values.Count != retained)
                    throw new InvalidOperationException("다른 등록 항목이 있어 키를 삭제하지 않았습니다.");
                int result = RegDeleteKeyExW(LocalMachine, section.Path, View64, 0);
                if (result != 0) throw new Win32Exception(result);
            }
        }
    }

    internal static Target FindTarget()
    {
        Target target = NativeDevice.SingleRender();
        RequireUsbParent(target, false);
        return target;
    }

    private static void RequireUsbParent(Target target, bool removing)
    {
        using (RegistryKey endpoint = MachineKeys.Open(target.Path))
        {
            if (endpoint == null && removing) return;
            if (endpoint == null || (!removing && !Object.Equals(endpoint.GetValue("DeviceState"), 1)))
                throw new InvalidOperationException("G321 헤드폰 재생 장치를 활성화하세요.");
            using (RegistryKey properties = MachineKeys.Open(target.Path + @"\Properties", MachineKeys.Query, true))
            {
                if (properties.GetValueKind(ParentProperty) != RegistryValueKind.String ||
                    !String.Equals(properties.GetValue(ParentProperty) as string, "{1}." + target.Parent, IgnoreCase))
                    throw new InvalidOperationException("재생 장치의 USB 연결 정보가 변경되었습니다.");
            }
        }
    }

    private static void RequireSameTarget(Target target, Target current)
    {
        if (target.Endpoint != current.Endpoint || !String.Equals(target.Parent, current.Parent, IgnoreCase))
            throw new InvalidOperationException("G321 연결 정보가 변경되었습니다.");
    }

    private sealed class RegEntry
    {
        internal readonly string Name;
        internal readonly object Data;
        internal readonly RegistryValueKind Kind;
        internal RegEntry(string name, object data)
        {
            Name = name;
            Data = data;
            Kind = data is int ? RegistryValueKind.DWord :
                data is string[] ? RegistryValueKind.MultiString : RegistryValueKind.String;
        }

        internal bool Matches(object actual)
        {
            if (Data is int) return Data.Equals(actual);
            if (Data is string) return String.Equals((string)Data, actual as string, IgnoreCase);
            var list = actual as string[];
            var expected = (string[])Data;
            if (list == null || list.Length != expected.Length) return false;
            for (int i = 0; i < expected.Length; i++)
                if (!String.Equals(list[i], expected[i], IgnoreCase)) return false;
            return true;
        }
    }

    private sealed class RegSection
    {
        internal readonly string Path;
        internal readonly RegEntry[] Entries;
        internal readonly bool Shared;
        internal bool IsOwner { get { return Path == ClassRoot + DirectClass; } }
        internal RegSection(string path, params RegEntry[] entries)
        {
            Path = path;
            Entries = entries;
            Shared = path.StartsWith(AudioPath, IgnoreCase);
        }
    }

    private static RegSection[] Registration(Target target, string dll)
    {
        // Ownership is recorded first, EFX binding last. Removal walks both lists backwards.
        return new[] {
            new RegSection(ClassRoot + DirectClass, new RegEntry(OwnerName, target.Endpoint),
                new RegEntry(ProtocolName, 1), new RegEntry("", "G321 Control PEQ")),
            new RegSection(ClassRoot + DirectClass + @"\InprocServer32", new RegEntry("", dll),
                new RegEntry("ThreadingModel", "Both")),
            new RegSection(EngineRoot + DirectClass,
                new RegEntry("FriendlyName", "G321 Control PEQ"), new RegEntry("Copyright", ""),
                new RegEntry("MajorVersion", 1), new RegEntry("MinorVersion", 0), new RegEntry("Flags", 15),
                new RegEntry("MinInputConnections", 1), new RegEntry("MaxInputConnections", 1),
                new RegEntry("MinOutputConnections", 1), new RegEntry("MaxOutputConnections", 1),
                new RegEntry("MaxInstances", -1), new RegEntry("NumAPOInterfaces", 1),
                new RegEntry("APOInterface0", "{FD7F2B29-24D0-4B5C-B177-592C39F9CA10}")),
            new RegSection(target.FxPath, new RegEntry(Modes + "7", new[] { DefaultMode }),
                new RegEntry(Effects + "7", DirectClass))
        };
    }

    private static RegSection[] CheckedRegistration(Target target, string dll)
    {
        string root = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
        if (String.IsNullOrEmpty(root) ||
            !String.Equals(dll, Path.Combine(root, @"G321 Control\Direct\g321_apo.dll"), IgnoreCase))
            throw new InvalidOperationException("설치할 EQ 모듈 경로가 올바르지 않습니다.");
        return Registration(target, dll);
    }

    private static bool ValidSettingsFrame(uint type, byte[] bytes, uint size)
    {
        if (type != (uint)RegistryValueKind.String || size < 2 || size > MaxSettingsBytes ||
            size > bytes.Length || (size & 1) != 0 || bytes[size - 2] != 0 || bytes[size - 1] != 0)
            return false;
        try
        {
            string data = new UnicodeEncoding(false, false, true).GetString(bytes, 0, (int)size - 2);
            return data.IndexOf('\0') < 0;
        }
        catch (DecoderFallbackException) { return false; }
    }

    private static Dictionary<string, object> RegistryValues(RegistryKey key, RegSection section = null,
        bool inspectSettings = false)
    {
        var values = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
        foreach (string name in key.GetValueNames())
        {
            if (section != null && section.IsOwner && String.Equals(name, SettingsName, IgnoreCase))
            {
                // Optional GUI-owned data is not a static registration entry. During
                // removal retain only its presence, never decode a damaged payload.
                values.Add(name, inspectSettings && MachineKeys.ValidSettings(key));
                continue;
            }
            RegistryValueKind kind = key.GetValueKind(name);
            // Keep unknown types distinguishable from absence, including REG_EXPAND_SZ.
            object value = null;
            if (kind == RegistryValueKind.String || kind == RegistryValueKind.DWord ||
                kind == RegistryValueKind.MultiString)
            {
                value = key.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
                if (value == null) throw new InvalidOperationException("레지스트리 값이 변경되었습니다.");
            }
            values.Add(name, value);
        }
        return values;
    }

    private static readonly Dictionary<string, string> AllowedEffects =
        new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase) {
            { Effects + "0", Headphone },
            { Effects + "3", "{5860E1C5-F95C-4A7A-8EC8-8AEF24F379A1}" },
            { Effects + "5", "{62DC1A93-AE24-464C-A43E-452F824C4250}" },
            { Effects + "6", "{637C490D-EEE3-4C0A-973F-371958802DA2}" },
            { Modes + "5", DefaultMode }, { Modes + "6", DefaultMode }
        };

    private static void CheckExistingEffects(Dictionary<string, object> values)
    {
        object value;
        if (!values.TryGetValue(Effects + "0", out value) || !String.Equals(value as string, Headphone, IgnoreCase))
            throw new InvalidOperationException("G321 헤드폰 출력인지 확인할 수 없습니다.");
        if (values.TryGetValue(Disabled, out value) && !Object.Equals(value, 0))
            throw new InvalidOperationException("Windows 오디오 향상 기능이 꺼져 있습니다. 설정은 변경하지 않았습니다.");
        foreach (var pair in values)
        {
            if (!pair.Key.StartsWith(Effects, IgnoreCase) && !pair.Key.StartsWith(Modes, IgnoreCase)) continue;
            string expected;
            var modes = pair.Value as string[];
            string actual = modes != null && modes.Length == 1 ? modes[0] : pair.Value as string;
            if (!AllowedEffects.TryGetValue(pair.Key, out expected) || !String.Equals(expected, actual, IgnoreCase))
                throw new InvalidOperationException("기존 오디오 효과와 충돌합니다: " + pair.Key);
        }
    }

    private static void RejectSharedBinding(Target target, string flow, string id, string name, object data)
    {
        if (flow == "Render" && String.Equals(id, target.Endpoint, IgnoreCase) &&
            String.Equals(name, Effects + "7", IgnoreCase)) return;
        string[] values = data as string[] ?? new[] { data as string };
        foreach (string value in values)
        {
            Guid parsed;
            if (Guid.TryParse(value, out parsed) && parsed == new Guid(DirectClass))
                throw new InvalidOperationException("다른 오디오 효과가 G321 EQ를 참조합니다. 자동 변경을 중단합니다.");
        }
    }

    private static void CheckSharedBindings(Target target)
    {
        foreach (string flow in new[] { "Render", "Capture" })
        {
            string path = AudioPath + flow;
            using (RegistryKey endpoints = MachineKeys.Open(path, MachineKeys.Enumerate | MachineKeys.Query, true))
            {
                foreach (string id in endpoints.GetSubKeyNames())
                using (RegistryKey fx = MachineKeys.Open(path + "\\" + id + @"\FxProperties", MachineKeys.Query))
                {
                    if (fx == null) continue;
                    foreach (string name in fx.GetValueNames())
                    {
                        RegistryValueKind kind = fx.GetValueKind(name);
                        if (kind != RegistryValueKind.String && kind != RegistryValueKind.MultiString &&
                            kind != RegistryValueKind.ExpandString) continue;
                        object data = fx.GetValue(name, null, RegistryValueOptions.DoNotExpandEnvironmentNames);
                        if (data == null) throw new InvalidOperationException("오디오 효과가 변경되었습니다.");
                        RejectSharedBinding(target, flow, id, name, data);
                    }
                }
            }
        }
    }

    private static void ValidateSection(RegSection section, Dictionary<string, object> values,
        string[] children, bool complete)
    {
        if (!section.Shared)
        {
            foreach (string child in children)
                if (section.Path != ClassRoot + DirectClass || !String.Equals(child, "InprocServer32", IgnoreCase))
                    throw new InvalidOperationException("소유하지 않은 등록 키가 있습니다.");
            if (section.IsOwner)
            {
                if (!values.ContainsKey(OwnerName))
                    throw new InvalidOperationException("G321 직접 등록 표식을 확인할 수 없습니다.");
                // Only the marker can predate protocol opt-in. In particular do
                // not adopt a legacy Direct registration lacking the version.
                if (!values.ContainsKey(ProtocolName) && (values.Count != 1 || children.Length != 0))
                    throw new InvalidOperationException("이전 설치에 사용한 설치 프로그램으로 먼저 제거하세요.");
                object valid;
                if (complete && values.TryGetValue(SettingsName, out valid) && !Object.Equals(valid, true))
                    throw new InvalidOperationException("직접 등록한 EQ 설정의 저장 형식이 올바르지 않습니다.");
            }
            foreach (string name in values.Keys)
                if (!(section.IsOwner && String.Equals(name, SettingsName, IgnoreCase)) &&
                    !Array.Exists(section.Entries, e => String.Equals(e.Name, name, IgnoreCase)))
                    throw new InvalidOperationException("소유하지 않은 등록 항목이 있습니다.");
        }
        foreach (RegEntry entry in section.Entries)
        {
            object actual;
            bool exists = values.TryGetValue(entry.Name, out actual);
            if (exists ? !entry.Matches(actual) : complete)
                throw new InvalidOperationException("EQ 등록이 변경되었거나 불완전합니다: " + section.Path + " " + entry.Name);
        }
    }

    private static void CheckOwned(Target target, RegSection[] sections, bool complete)
    {
        bool versionedOwner = false, hasDependent = false;
        foreach (RegSection section in sections)
        using (RegistryKey key = MachineKeys.Open(section.Path))
        {
            if (key == null)
            {
                if (complete) throw new InvalidOperationException("EQ 등록 키가 없습니다: " + section.Path);
                continue;
            }
            var values = RegistryValues(key, section, complete);
            ValidateSection(section, values, section.Shared ? new string[0] : key.GetSubKeyNames(), complete);
            if (complete && section.Shared)
            {
                values.Remove(Modes + "7");
                values.Remove(Effects + "7");
                CheckExistingEffects(values);
            }
            if (section.IsOwner) versionedOwner = values.ContainsKey(ProtocolName);
            else if (!section.Shared || values.ContainsKey(Effects + "7") || values.ContainsKey(Modes + "7"))
                hasDependent = true;
        }
        if (hasDependent && !versionedOwner)
            throw new InvalidOperationException("G321 직접 등록 표식을 찾을 수 없어 자동 제거를 중단했습니다.");
        CheckSharedBindings(target);
    }

    internal static void CheckNew(Target target, string dll)
    {
        CheckedRegistration(target, dll);
        RequireSameTarget(target, FindTarget());
        foreach (string root in new[] { ClassRoot, EngineRoot })
        {
            using (MachineKeys.Open(root.TrimEnd('\\'), MachineKeys.Create, true)) { }
            foreach (string id in new[] { DirectClass, ComponentClass })
            using (RegistryKey existing = MachineKeys.Open(root + id))
                if (existing != null) throw new InvalidOperationException("기존 G321 EQ 등록을 먼저 제거하세요.");
        }
        using (RegistryKey fx = MachineKeys.Open(target.FxPath, MachineKeys.Query | MachineKeys.Set, true))
            CheckExistingEffects(RegistryValues(fx));
        CheckSharedBindings(target);
    }

    internal static void Register(Target target, string dll)
    {
        CheckNew(target, dll);
        RegSection[] sections = CheckedRegistration(target, dll);
        foreach (RegSection section in sections)
        {
            if (section.Shared)
            {
                RequireSameTarget(target, FindTarget());
                CheckSharedBindings(target);
            }
            using (RegistryKey key = section.Shared ?
                MachineKeys.Open(section.Path, MachineKeys.Query | MachineKeys.Set, true) : MachineKeys.Fresh(section.Path))
            {
                if (section.Shared) CheckExistingEffects(RegistryValues(key));
                foreach (RegEntry entry in section.Entries)
                {
                    var current = RegistryValues(key, section);
                    if (current.ContainsKey(entry.Name))
                        throw new InvalidOperationException("다른 등록이 감지되어 작업을 중단했습니다.");
                    if (section.Shared && entry.Name == Effects + "7")
                    {
                        object stagedMode;
                        if (!current.TryGetValue(Modes + "7", out stagedMode) || !section.Entries[0].Matches(stagedMode))
                            throw new InvalidOperationException("등록 중 EQ 모드가 변경되었습니다.");
                        current.Remove(Modes + "7");
                        CheckExistingEffects(current);
                    }
                    key.SetValue(entry.Name, entry.Data, entry.Kind);
                }
                key.Flush();
            }
        }
        RequireSameTarget(target, FindTarget());
        CheckOwned(target, sections, true);
    }

    internal static void Unregister(Target target, string dll)
    {
        RegSection[] sections = CheckedRegistration(target, dll);
        RequireUsbParent(target, true);
        CheckOwned(target, sections, false);
        for (int i = sections.Length - 1; i >= 0; i--)
        {
            RegSection section = sections[i];
            using (RegistryKey key = MachineKeys.Open(section.Path))
            {
                if (key == null) continue;
                var values = RegistryValues(key, section);
                if (section.Shared && !values.ContainsKey(Effects + "7") && !values.ContainsKey(Modes + "7")) continue;
            }
            if (section.Shared) RequireUsbParent(target, true);
            else CheckSharedBindings(target);
            using (RegistryKey key = MachineKeys.Open(section.Path, MachineKeys.Query | MachineKeys.Set |
                (section.Shared ? 0 : MachineKeys.Enumerate), true))
            {
                for (int j = section.Entries.Length - 1; j >= 0; j--)
                {
                    RegEntry entry = section.Entries[j];
                    if (entry.Name == OwnerName) continue;
                    var values = RegistryValues(key, section);
                    ValidateSection(section, values, section.Shared ? new string[0] : key.GetSubKeyNames(), false);
                    if (entry.Name == ProtocolName)
                    {
                        // The exact reserved name belongs to this endpoint/version
                        // even if the JSON, type or length is corrupt. Leave both
                        // static markers intact for safe retries until DeleteSection.
                        if (values.ContainsKey(SettingsName)) key.DeleteValue(SettingsName, true);
                    }
                    else if (values.ContainsKey(entry.Name)) key.DeleteValue(entry.Name, true);
                }
                key.Flush();
            }
            if (!section.Shared) MachineKeys.DeleteSection(section);
        }
    }

    private static void RegistryReject(Action action)
    {
        try { action(); }
        catch (InvalidOperationException) { return; }
        throw new InvalidOperationException("Unsafe registry fixture was accepted.");
    }

    // Pure fixtures only: no PnP, registry, ACL or filesystem access.
    internal static void TestRegistry()
    {
        const string id = "{abcdef12-3456-7890-abcd-ef0123456789}";
        const string parent = UsbPrefix + "unit-1";
        var target = new Target(id.ToUpperInvariant(), parent);
        RequireSameTarget(target, new Target(id, parent.ToLowerInvariant()));
        RegistryReject(() => new Target(id.Trim('{', '}'), parent));
        RegistryReject(() => new Target(id, parent + @"\extra"));
        RegistryReject(() => new Target(id, parent.Replace("MI_00", "MI_03")));
        RegistryReject(() => RequireSameTarget(target, new Target(id, parent + "2")));

        var values = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
        values.Add(Effects + "0", Headphone);
        values.Add(Modes + "5", new[] { DefaultMode });
        values.Add(Disabled, 0);
        CheckExistingEffects(values);
        foreach (string name in new[] { Disabled, Effects + "7", Modes + "7", Effects + "15", Effects + "5" })
        {
            values[name] = 1;
            RegistryReject(() => CheckExistingEffects(values));
            values.Remove(name);
        }
        RejectSharedBinding(target, "Render", id, Effects + "7", DirectClass);
        RejectSharedBinding(target, "Capture", id, Effects + "15", new[] { DefaultMode, ComponentClass });
        RegistryReject(() => RejectSharedBinding(target, "Render", ComponentClass, Effects + "15",
            new[] { DefaultMode, DirectClass }));
        RegistryReject(() => RejectSharedBinding(target, "Capture", id, Effects + "7", DirectClass));
        RegistryReject(() => RejectSharedBinding(target, "Render", id, Effects + "5", DirectClass));
        RegistryReject(() => RejectSharedBinding(target, "Render", id, Effects + "15",
            new[] { ComponentClass, DirectClass.Trim('{', '}') }));

        RegSection[] sections = Registration(target, @"C:\Fixture\g321_apo.dll");
        if (sections.Length != 4 || !sections[3].Shared || sections[3].Entries.Length != 2 ||
            sections[3].Entries[0].Kind != RegistryValueKind.MultiString ||
            sections[3].Entries[1].Name != Effects + "7" || sections[0].Entries[0].Name != OwnerName ||
            sections[0].Entries.Length != 3 || sections[0].Entries[1].Name != ProtocolName ||
            sections[0].Entries[1].Kind != RegistryValueKind.DWord || !sections[0].Entries[1].Matches(1))
            throw new InvalidOperationException("Registration order changed.");

        byte[] limit = Encoding.Unicode.GetBytes(new string('a', 8191) + "\0");
        if (!ValidSettingsFrame(1, limit, 16384) || ValidSettingsFrame(1, limit, 16386) ||
            ValidSettingsFrame(1, limit, 16382) || ValidSettingsFrame(1, limit, 16383) ||
            ValidSettingsFrame(2, limit, 16384) || ValidSettingsFrame(1, new byte[4], 4) ||
            ValidSettingsFrame(1, new byte[] { 0, 0xd8, 0, 0 }, 4))
            throw new InvalidOperationException("Invalid direct settings wire format check.");

        var owner = sections[0];
        var empty = new string[0];
        values.Clear();
        foreach (RegEntry entry in owner.Entries) values.Add(entry.Name, entry.Data);
        values[SettingsName] = true; // a verified frame
        ValidateSection(owner, values, empty, true);
        values[SettingsName] = false;
        RegistryReject(() => ValidateSection(owner, values, empty, true));
        ValidateSection(owner, values, empty, false); // a corrupt reserved value is removable
        values[ProtocolName] = "1";
        RegistryReject(() => ValidateSection(owner, values, empty, false));
        values[ProtocolName] = 2;
        RegistryReject(() => ValidateSection(owner, values, empty, false));
        values.Remove(ProtocolName);
        RegistryReject(() => ValidateSection(owner, values, empty, false));
        values.Remove(SettingsName);
        RegistryReject(() => ValidateSection(owner, values, empty, false)); // pre-version install
        values.Remove("");
        ValidateSection(owner, values, empty, false); // marker-only interrupted install
        RegistryReject(() => ValidateSection(owner, values, new[] { "InprocServer32" }, false));
        values[SettingsName] = true;
        RegistryReject(() => ValidateSection(owner, values, empty, false));
        values[ProtocolName] = 1;
        values.Remove(OwnerName);
        RegistryReject(() => ValidateSection(owner, values, empty, false));
        values.Clear();
        values.Add(SettingsName, true);
        RegistryReject(() => ValidateSection(sections[1], values, empty, false));
        foreach (RegSection section in sections)
        {
            values.Clear();
            string[] children = new string[0];
            RegistryReject(() => ValidateSection(section, values, children, true));
            foreach (RegEntry entry in section.Entries)
            {
                values.Add(entry.Name, entry.Data);
                ValidateSection(section, values, children, false);
            }
            ValidateSection(section, values, children, true);
            values.Add("unrelated", 1);
            if (section.Shared)
            {
                ValidateSection(section, values, children, true);
                values[Modes + "7"] = DefaultMode;
                RegistryReject(() => ValidateSection(section, values, children, false));
            }
            else
            {
                RegistryReject(() => ValidateSection(section, values, children, false));
                values.Remove("unrelated");
                RegistryReject(() => ValidateSection(section, values, new[] { "foreign" }, false));
            }
            values[section.Entries[0].Name] = "changed";
            RegistryReject(() => ValidateSection(section, values, children, false));
        }
    }
}
