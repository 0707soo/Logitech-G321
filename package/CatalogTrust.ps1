# Verify a file against this specific catalog, not another catalog in the system store.
# Kernel-policy verification at packaging time and PnP's own trust checks remain mandatory.
function Assert-CatalogMembers([string]$Catalog,[string[]]$Members){
    if(!('G321.CatalogTrust' -as [type])){
        Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
namespace G321 {
    public static class CatalogTrust {
        [StructLayout(LayoutKind.Sequential, CharSet=CharSet.Unicode)]
        struct Catalog {
            public uint size, version;
            public string path, tag, member;
            public IntPtr file, hash;
            public uint count;
            public IntPtr context, admin;
        }
        [StructLayout(LayoutKind.Sequential)]
        struct Trust {
            public uint size;
            public IntPtr policy, client;
            public uint ui, revocation, choice;
            public IntPtr info;
            public uint action;
            public IntPtr state, url;
            public uint flags, uiContext;
            public IntPtr settings;
        }
        [DllImport("wintrust.dll", ExactSpelling=true, CharSet=CharSet.Unicode)]
        static extern bool CryptCATAdminAcquireContext2(out IntPtr admin, ref Guid subsystem, string algorithm, IntPtr policy, uint flags);
        [DllImport("wintrust.dll", ExactSpelling=true)]
        static extern bool CryptCATAdminReleaseContext(IntPtr admin, uint flags);
        [DllImport("wintrust.dll", ExactSpelling=true)]
        static extern bool CryptCATAdminCalcHashFromFileHandle2(IntPtr admin, IntPtr file, ref uint count, [Out] byte[] buffer, uint flags);
        [DllImport("wintrust.dll", ExactSpelling=true)]
        static extern int WinVerifyTrust(IntPtr hwnd, ref Guid action, ref Trust data);

        public static void Check(string catalog, string member) {
            Guid driver = new Guid("F750E6C3-38EE-11D1-85E5-00C04FC295EE");
            Guid verify = new Guid("00AAC56B-CD44-11D0-8CC2-00C04FC295EE");
            IntPtr admin;
            if (!CryptCATAdminAcquireContext2(out admin, ref driver, "SHA256", IntPtr.Zero, 0))
                throw new InvalidOperationException("Unable to initialize catalog verification.");
            try {
                using (FileStream stream = File.OpenRead(member)) {
                    IntPtr file = stream.SafeFileHandle.DangerousGetHandle();
                    byte[] hash = new byte[32];
                    uint count = (uint)hash.Length;
                    if (!CryptCATAdminCalcHashFromFileHandle2(admin, file, ref count, hash, 0) || count != hash.Length)
                        throw new InvalidOperationException("Unable to calculate catalog hash: " + member);
                    stream.Position = 0;
                    Catalog info = new Catalog {
                        size=(uint)Marshal.SizeOf(typeof(Catalog)), path=catalog, member=member, file=file,
                        tag=BitConverter.ToString(hash).Replace("-",""), admin=admin
                    };
                    IntPtr data = Marshal.AllocHGlobal((int)info.size);
                    try {
                        Marshal.StructureToPtr(info, data, false);
                        try {
                            Trust request = new Trust {
                                size=(uint)Marshal.SizeOf(typeof(Trust)), ui=2, choice=2, info=data, flags=0x80
                            };
                            int result=WinVerifyTrust(new IntPtr(-1),ref verify,ref request);
                            if(result!=0) throw new InvalidOperationException("Catalog verification failed for " + member + ": " + result.ToString("X8"));
                        } finally { Marshal.DestroyStructure(data, typeof(Catalog)); }
                    } finally { Marshal.FreeHGlobal(data); }
                }
            } finally { CryptCATAdminReleaseContext(admin, 0); }
        }
    }
}
'@
    }
    foreach($member in $Members){[G321.CatalogTrust]::Check($Catalog,$member)}
}