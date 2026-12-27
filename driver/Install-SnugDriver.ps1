# Snug 的管理员入口将已校验的驱动归档和清单写入 System32 下的专用目录。
[CmdletBinding()]
param(
    [ValidateSet('Install', 'Uninstall', 'Status')]
    [string]$Action = 'Install'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$hardwareId = 'Root\VirtualDisplayDriver'
$expectedFiles = @('VirtualDisplayDriver.inf', 'VirtualDisplayDriver.cat', 'VirtualDisplayDriver.dll',
    'LICENSE.txt', 'DRIVER-LOGGER-LICENSE.txt')
$certificateName = 'Snug-Self-Signed.cer'

function Get-TargetDevice([switch]$PresentOnly) {
    $parameters = @{ ErrorAction = 'Stop' }
    if ($PresentOnly) { $parameters.PresentOnly = $true }
    foreach ($device in @(Get-PnpDevice @parameters)) {
        if ($device.Class -ine 'Display') { continue }
        $ids = (Get-PnpDeviceProperty -InstanceId $device.InstanceId -KeyName 'DEVPKEY_Device_HardwareIds').Data
        if ($ids -notcontains $hardwareId) { continue }
        if ($device.InstanceId -notmatch '\AROOT\\DISPLAY\\[0-9A-F]+\z') {
            throw "发现 Snug 虚拟显示硬件 ID 出现在不受支持的设备实例：$($device.InstanceId)"
        }
        $device
    }
}

function Get-TargetProperty([string]$InstanceId, [string]$KeyName) {
    $property = Get-PnpDeviceProperty -InstanceId $InstanceId -KeyName $KeyName
    if ($property.Type -ne 'Empty') { $property.Data }
}

function Assert-InstallContext {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    try {
        $principal = [Security.Principal.WindowsPrincipal]::new($identity)
        if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator) -or
            -not [Environment]::Is64BitProcess) {
            throw '请从 Snug 的设置页启动驱动安装（需要 64 位管理员进程）。'
        }
    } finally { $identity.Dispose() }
    $directory = [IO.DirectoryInfo]::new($PSScriptRoot)
    if ($directory.Parent.FullName -ine [Environment]::SystemDirectory -or
        $directory.Name -cnotmatch '\Asnug-driver-[0-9]+-[0-9]+\z' -or
        ($directory.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw '请从 Snug 的设置页启动驱动安装。'
    }
}

function Get-StreamSha256([IO.Stream]$Stream) {
    $hash = [Security.Cryptography.SHA256]::Create()
    try { ([BitConverter]::ToString($hash.ComputeHash($Stream))).Replace('-', '') }
    finally { $hash.Dispose() }
}

function Get-Sha256([string]$Path) {
    $stream = [IO.File]::OpenRead($Path)
    try { Get-StreamSha256 $stream }
    finally { $stream.Dispose() }
}

function Ensure-SigningCertificateTrusted($Manifest) {
    $signaturePolicy = if ($Manifest.PSObject.Properties['signaturePolicy']) {
        [string]$Manifest.signaturePolicy
    } else {
        'kernel'
    }
    if ($signaturePolicy -cne 'self-signed') { return }

    $expectedThumbprint = [string]$Manifest.signerThumbprint
    if ($expectedThumbprint -notmatch '\A[0-9A-Fa-f]{40}\z') {
        throw '自签驱动清单缺少有效的签名证书指纹。'
    }
    $certificatePath = Join-Path $PSScriptRoot $certificateName
    if (-not (Test-Path -LiteralPath $certificatePath -PathType Leaf)) {
        throw "缺少内嵌签名证书：$certificateName"
    }

    $certificate = [Security.Cryptography.X509Certificates.X509Certificate2]::new($certificatePath)
    try {
        if ($certificate.Thumbprint -ine $expectedThumbprint) {
            throw "内嵌签名证书指纹与驱动清单不一致：$($certificate.Thumbprint)"
        }

        $stores = @(
            [pscustomobject]@{
                Name = [Security.Cryptography.X509Certificates.StoreName]::Root
                Label = 'LocalMachine\\Root'
            }
            [pscustomobject]@{
                Name = [Security.Cryptography.X509Certificates.StoreName]::TrustedPublisher
                Label = 'LocalMachine\\TrustedPublisher'
            }
        )
        foreach ($entry in $stores) {
            $store = [Security.Cryptography.X509Certificates.X509Store]::new(
                $entry.Name,
                [Security.Cryptography.X509Certificates.StoreLocation]::LocalMachine
            )
            try {
                $store.Open([Security.Cryptography.X509Certificates.OpenFlags]::ReadWrite)
                $matches = @($store.Certificates | Where-Object { $_.Thumbprint -ieq $expectedThumbprint })
                if ($matches.Count -eq 0) {
                    $store.Add($certificate)
                    Write-Host "已将 Snug 驱动证书导入 $($entry.Label)（指纹 $expectedThumbprint）。"
                } else {
                    Write-Host "Snug 驱动证书已在 $($entry.Label) 中（指纹 $expectedThumbprint）。"
                }
            } finally {
                $store.Close()
                $store.Dispose()
            }
        }
    } finally {
        $certificate.Dispose()
    }
}

function Expand-VerifiedPackage($Manifest, [string]$Zip, [string]$Destination) {
    Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
    $stream = [IO.File]::OpenRead($Zip)
    try {
        if ((Get-StreamSha256 $stream) -ine $Manifest.archiveSha256) { throw '驱动归档哈希与清单不一致。' }
        $stream.Position = 0
        $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            if ($archive.Entries.Count -ne $expectedFiles.Count) { throw '驱动归档的文件数量错误。' }
            $seen = [Collections.Generic.HashSet[string]]::new([StringComparer]::Ordinal)
            foreach ($entry in $archive.Entries) {
                if ($entry.FullName -cnotin $expectedFiles -or -not $seen.Add($entry.FullName) -or
                    $entry.Length -lt 1 -or $entry.Length -gt 64MB) {
                    throw '驱动归档包含无效文件。'
                }
            }

            New-Item -ItemType Directory -Path $Destination | Out-Null
            foreach ($entry in $archive.Entries) {
                $name = $entry.FullName
                $path = Join-Path $Destination $name
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path, $false)
                if ((Get-Sha256 $path) -ine $Manifest.files.PSObject.Properties[$name].Value) {
                    throw "驱动文件哈希与清单不一致：$name"
                }
            }
        } finally { $archive.Dispose() }
    } finally { $stream.Dispose() }
}

function Initialize-PnpApi {
    if ('SnugPnpInstaller' -as [type]) { return }
    # Windows PowerShell 用临时目录编译 P/Invoke 声明，目录与安装包同样受 ACL 保护。
    $oldTemp = $env:TEMP
    $oldTmp = $env:TMP
    try {
        $env:TEMP = $PSScriptRoot
        $env:TMP = $PSScriptRoot
        Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

[assembly: DefaultDllImportSearchPaths(DllImportSearchPath.System32)]

public static class SnugPnpInstaller {
    private static readonly Guid DisplayClass = new Guid("4d36e968-e325-11ce-bfc1-08002be10318");
    private const string HardwareId = @"Root\VirtualDisplayDriver";
    private const int MaxPath = 260;
    private const int DriverStringLength = 256;
    private const uint DestinationPath = 1;
    private const uint GenerateRootId = 1;
    private const uint HardwareIdProperty = 1;
    private const uint MultiString = 7;
    private const uint RegisterDevice = 0x19;
    private const uint RemoveDevice = 5;
    private const uint RemoveGlobal = 1;
    private const uint SingleInfAndQuiet = 0x00810000;
    private const uint CompatibleDrivers = 2;
    private const uint NoFinishInstallUi = 2;
    private const uint NoSuchDevNode = 0x0d;
    private const int NoMoreItems = 259;

    [StructLayout(LayoutKind.Sequential)]
    private struct Device {
        public uint Size;
        public Guid Class;
        public uint Node;
        public IntPtr Reserved;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct InstallParams {
        public uint Size, Flags, ExtendedFlags;
        public IntPtr Window, FileCallback, FileContext, Queue, ClassReserved;
        public uint Reserved;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = MaxPath)] public string Inf;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct Driver {
        public uint Size, Type;
        public IntPtr Reserved;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = DriverStringLength)] public string Description;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = DriverStringLength)] public string Manufacturer;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = DriverStringLength)] public string Provider;
        public System.Runtime.InteropServices.ComTypes.FILETIME Date;
        public ulong Version;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct RemoveParams {
        public uint HeaderSize, Function, Scope, Profile;
    }

    private sealed class DeviceSet : SafeHandleZeroOrMinusOneIsInvalid {
        private DeviceSet() : base(true) {}
        protected override bool ReleaseHandle() { return SetupDiDestroyDeviceInfoList(handle); }
    }

    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupCopyOEMInfW(string sourceInf, string media, uint sourceType, uint style,
        StringBuilder publishedInf, uint capacity, IntPtr required, IntPtr nameComponent);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupGetInfDriverStoreLocationW(string publishedInf, IntPtr platform, string locale,
        StringBuilder storeInf, uint capacity, IntPtr required);
    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern DeviceSet SetupDiCreateDeviceInfoList(ref Guid classGuid, IntPtr parent);
    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiDestroyDeviceInfoList(IntPtr set);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiOpenDeviceInfoW(DeviceSet set, string instanceId,
        IntPtr parent, uint flags, ref Device device);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiCreateDeviceInfoW(DeviceSet set, string className, ref Guid classGuid,
        string description, IntPtr parent, uint flags, ref Device device);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiSetDeviceRegistryPropertyW(DeviceSet set, ref Device device, uint property,
        byte[] value, uint bytes);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiGetDeviceRegistryPropertyW(DeviceSet set, ref Device device, uint property,
        out uint type, byte[] value, uint bytes, out uint required);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiGetDeviceInstanceIdW(DeviceSet set, ref Device device,
        StringBuilder id, uint capacity, IntPtr required);
    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiCallClassInstaller(uint function, DeviceSet set, ref Device device);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiSetClassInstallParamsW(DeviceSet set, ref Device device,
        ref RemoveParams parameters, uint size);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiGetDeviceInstallParamsW(DeviceSet set, ref Device device, ref InstallParams parameters);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiSetDeviceInstallParamsW(DeviceSet set, ref Device device, ref InstallParams parameters);
    [DllImport("setupapi.dll", SetLastError = true)]
    private static extern bool SetupDiBuildDriverInfoList(DeviceSet set, ref Device device, uint type);
    [DllImport("setupapi.dll", SetLastError = true, CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern bool SetupDiEnumDriverInfoW(DeviceSet set, ref Device device, uint type, uint index, ref Driver driver);
    [DllImport("newdev.dll", SetLastError = true)]
    private static extern bool DiInstallDevice(IntPtr parent, DeviceSet set, ref Device device, ref Driver driver,
        uint flags, [MarshalAs(UnmanagedType.Bool)] out bool reboot);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetNamedPipeServerProcessId(SafePipeHandle pipe, out uint processId);
    [DllImport("cfgmgr32.dll", ExactSpelling = true)]
    private static extern uint CM_Get_Child(out uint child, uint device, uint flags);

    private static void Check(bool success, string operation) {
        if (!success) {
            int code = Marshal.GetLastWin32Error();
            throw new Win32Exception(code, operation + ": " + new Win32Exception(code).Message);
        }
    }

    public static string PublishPackage(string inf) {
        var published = new StringBuilder(MaxPath);
        Check(SetupCopyOEMInfW(inf, null, DestinationPath, 0, published, MaxPath, IntPtr.Zero, IntPtr.Zero),
            "SetupCopyOEMInf");
        return published.ToString();
    }

    public static string GetStoreInf(string publishedInf) {
        var inf = new StringBuilder(MaxPath);
        Check(SetupGetInfDriverStoreLocationW(publishedInf, IntPtr.Zero, null, inf, MaxPath, IntPtr.Zero),
            "SetupGetInfDriverStoreLocation");
        return inf.ToString();
    }

    public sealed class Result {
        public string InstanceId;
        public bool NeedsReboot;
    }

    public static Result Install(string publishedInf, string existingId, Version expectedVersion) {
        Guid display = DisplayClass;
        using (var set = SetupDiCreateDeviceInfoList(ref display, IntPtr.Zero)) {
            Check(!set.IsInvalid, "SetupDiCreateDeviceInfoList");
            var device = new Device { Size = (uint)Marshal.SizeOf(typeof(Device)) };
            bool created = false;
            try {
                if (String.IsNullOrEmpty(existingId)) {
                    Check(SetupDiCreateDeviceInfoW(set, "Display", ref display, "Snug Virtual Display", IntPtr.Zero,
                        GenerateRootId, ref device), "SetupDiCreateDeviceInfo");
                    byte[] ids = Encoding.Unicode.GetBytes(HardwareId + "\0\0");
                    Check(SetupDiSetDeviceRegistryPropertyW(set, ref device, HardwareIdProperty, ids, (uint)ids.Length),
                        "SetupDiSetDeviceRegistryProperty");
                    Check(SetupDiCallClassInstaller(RegisterDevice, set, ref device), "DIF_REGISTERDEVICE");
                    created = true;
                } else {
                    Check(SetupDiOpenDeviceInfoW(set, existingId, IntPtr.Zero, 0, ref device), "SetupDiOpenDeviceInfo");
                }

                AssertTarget(set, ref device);
                var id = new StringBuilder(MaxPath);
                Check(SetupDiGetDeviceInstanceIdW(set, ref device, id, MaxPath, IntPtr.Zero), "SetupDiGetDeviceInstanceId");
                if (!System.Text.RegularExpressions.Regex.IsMatch(id.ToString(), @"\AROOT\\DISPLAY\\[0-9A-F]+\z",
                    System.Text.RegularExpressions.RegexOptions.IgnoreCase | System.Text.RegularExpressions.RegexOptions.CultureInvariant))
                    throw new InvalidDataException("The device instance is outside the supported Display root namespace.");
                var options = new InstallParams { Size = (uint)Marshal.SizeOf(typeof(InstallParams)) };
                Check(SetupDiGetDeviceInstallParamsW(set, ref device, ref options), "SetupDiGetDeviceInstallParams");
                options.Flags |= SingleInfAndQuiet;
                options.Inf = publishedInf;
                Check(SetupDiSetDeviceInstallParamsW(set, ref device, ref options), "SetupDiSetDeviceInstallParams");
                Check(SetupDiBuildDriverInfoList(set, ref device, CompatibleDrivers), "SetupDiBuildDriverInfoList");

                var driver = new Driver { Size = (uint)Marshal.SizeOf(typeof(Driver)) };
                Check(SetupDiEnumDriverInfoW(set, ref device, CompatibleDrivers, 0, ref driver), "SetupDiEnumDriverInfo");
                var extra = new Driver { Size = driver.Size };
                bool hasExtra = SetupDiEnumDriverInfoW(set, ref device, CompatibleDrivers, 1, ref extra);
                if (hasExtra || Marshal.GetLastWin32Error() != NoMoreItems)
                    throw new InvalidDataException("Expected one matching driver in the published INF.");
                ulong version = driver.Version;
                if (expectedVersion != new Version((int)(version >> 48), (int)((version >> 32) & 0xffff),
                    (int)((version >> 16) & 0xffff), (int)(version & 0xffff)))
                    throw new InvalidDataException("The selected driver version differs from the verified package.");

                AssertTarget(set, ref device);
                uint child;
                uint childResult = CM_Get_Child(out child, device.Node, 0);
                if (childResult == 0)
                    throw new InvalidOperationException("The target still has display devices attached. Close the virtual screens before installing.");
                if (childResult != NoSuchDevNode)
                    throw new InvalidOperationException("Cannot confirm the target has no attached display devices (ConfigMgr " + childResult + ").");
                bool reboot;
                Check(DiInstallDevice(IntPtr.Zero, set, ref device, ref driver, NoFinishInstallUi, out reboot),
                    "DiInstallDevice");
                return new Result { InstanceId = id.ToString(), NeedsReboot = reboot };
            } catch (Exception installError) {
                if (created) {
                    try {
                        var removal = new RemoveParams { HeaderSize = 8, Function = RemoveDevice, Scope = RemoveGlobal };
                        Check(SetupDiSetClassInstallParamsW(set, ref device, ref removal, (uint)Marshal.SizeOf(removal)),
                            "SetupDiSetClassInstallParams");
                        Check(SetupDiCallClassInstaller(RemoveDevice, set, ref device), "DIF_REMOVE");
                    } catch (Exception removalError) {
                        throw new AggregateException("Installation failed and the new device could not be removed.",
                            installError, removalError);
                    }
                }
                throw;
            }
        }
    }

    private static void AssertTarget(DeviceSet set, ref Device device) {
        byte[] ids = new byte[4096];
        uint required, type;
        Check(SetupDiGetDeviceRegistryPropertyW(set, ref device, HardwareIdProperty, out type,
            ids, (uint)ids.Length, out required), "SetupDiGetDeviceRegistryProperty");
        if (device.Class != DisplayClass || type != MultiString || required < 4 || required > ids.Length
            || required % 2 != 0)
            throw new InvalidDataException("Unexpected virtual display device identity.");
        string[] values = Encoding.Unicode.GetString(ids, 0, (int)required).Split('\0');
        if (Array.Find(values, value => String.Equals(value, HardwareId, StringComparison.OrdinalIgnoreCase)) == null)
            throw new InvalidDataException("The device does not declare the exact Snug virtual display hardware ID.");
    }
}
'@
    } finally {
        $env:TEMP = $oldTemp
        $env:TMP = $oldTmp
    }
}

function Test-RunningPackage([string]$Version, [string]$DllSha256) {
    $pipe = [IO.Pipes.NamedPipeClientStream]::new('.', 'virtualdisplaydriver', [IO.Pipes.PipeDirection]::In,
        [IO.Pipes.PipeOptions]::Asynchronous, [Security.Principal.TokenImpersonationLevel]::Anonymous)
    $process = $null
    try {
        $pipe.Connect(500)
        [uint32]$server = 0
        if (-not [SnugPnpInstaller]::GetNamedPipeServerProcessId($pipe.SafePipeHandle, [ref]$server)) { return $false }
        $process = Get-Process -Id $server
        if ($process.ProcessName -ine 'WUDFHost') { return $false }
        $modules = @($process.Modules | Where-Object ModuleName -IEQ 'VirtualDisplayDriver.dll')
        return ($modules.Count -eq 1 -and $modules[0].FileVersionInfo.FileVersion -ceq $Version -and
            (Get-Sha256 $modules[0].FileName) -ieq $DllSha256)
    } catch {
        return $false
    } finally {
        if ($null -ne $process) { $process.Dispose() }
        $pipe.Dispose()
    }
}

function Install-BundledPackage {
    $manifestPath = Join-Path $PSScriptRoot 'driver-package.json'
    $zipPath = Join-Path $PSScriptRoot 'virtual-desktop-driver-installer-x64.zip'
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ($manifest.driverVersion -isnot [string] -or $manifest.driverVersion -notmatch '\A\d{1,5}(\.\d{1,5}){3}\z' -or
        $manifest.archiveSha256 -isnot [string] -or $manifest.archiveSha256 -notmatch '\A[0-9A-Fa-f]{64}\z' -or
        $manifest.driverDate -isnot [string] -or $manifest.driverDate -notmatch '\A\d{2}/\d{2}/\d{4}\z') {
        throw '内嵌驱动包清单格式错误。'
    }
    $version = [version]$manifest.driverVersion
    if ($version -eq [version]'0.0.0.0' -or
        @($version.Major, $version.Minor, $version.Build, $version.Revision).Where({ $_ -ge 65535 }).Count -ne 0) {
        throw '内嵌驱动版本不符合 Windows INF 的要求。'
    }
    $date = [datetime]::ParseExact($manifest.driverDate, 'MM/dd/yyyy', [Globalization.CultureInfo]::InvariantCulture)
    foreach ($name in $expectedFiles) {
        $entry = $manifest.files.PSObject.Properties[$name]
        if ($null -eq $entry -or $entry.Value -isnot [string] -or $entry.Value -notmatch '\A[0-9A-Fa-f]{64}\z') {
            throw "内嵌驱动包清单缺少有效文件哈希：$name"
        }
    }
    $destination = Join-Path $PSScriptRoot 'package'
    Expand-VerifiedPackage $manifest $zipPath $destination
    $inf = Join-Path $destination 'VirtualDisplayDriver.inf'
    $dll = Join-Path $destination 'VirtualDisplayDriver.dll'
    $infText = [IO.File]::ReadAllText($inf)
    $driverVer = [regex]::Matches($infText, '(?im)^[ \t]*DriverVer[ \t]*=[ \t]*([^,\r\n;]+),([^\r\n;]+)')
    $dllVersion = [Diagnostics.FileVersionInfo]::GetVersionInfo($dll)
    if ($driverVer.Count -ne 1 -or $driverVer[0].Groups[1].Value.Trim() -cne $manifest.driverDate -or
        $driverVer[0].Groups[2].Value.Trim() -cne $manifest.driverVersion -or
        $dllVersion.FileVersion -cne $manifest.driverVersion -or $dllVersion.ProductVersion -cne $manifest.driverVersion) {
        throw '驱动 INF 日期、版本或 DLL 版本与清单不一致。'
    }

    $present = @(Get-TargetDevice -PresentOnly)
    $all = @(Get-TargetDevice)
    if ($present.Count -gt 1 -or $all.Count -ne $present.Count) {
        throw '发现多个或未连接的同型号虚拟显示设备，无法唯一选择安装目标。'
    }
    $instance = $null
    $currentVersion = $null
    $currentDate = $null
    $currentInf = $null
    if ($present.Count -eq 1) {
        $instance = $present[0].InstanceId
        $currentVersion = Get-TargetProperty $instance 'DEVPKEY_Device_DriverVersion'
        $currentDate = Get-TargetProperty $instance 'DEVPKEY_Device_DriverDate'
        $currentInf = Get-TargetProperty $instance 'DEVPKEY_Device_DriverInfPath'
        if (($currentVersion -and [version]$currentVersion -gt $version) -or
            ($currentDate -and ([datetime]$currentDate).ToUniversalTime().Date -gt $date)) {
            throw '当前驱动版本或日期更新，请使用更新的 Snug 驱动包。'
        }
    }

    Initialize-PnpApi
    # 自签发行先导入已固定指纹的公开证书，再按 Windows 签名和驱动存储策略导入，
    # 最后验证它实际对应相同的 INF、CAT 和 DLL。
    Ensure-SigningCertificateTrusted $manifest
    $publishedInf = [SnugPnpInstaller]::PublishPackage($inf)
    $publishedName = [IO.Path]::GetFileName($publishedInf)
    $systemInf = Join-Path ([IO.Directory]::GetParent([Environment]::SystemDirectory).FullName) 'INF'
    if ($publishedName -notmatch '\Aoem\d+\.inf\z' -or [IO.Path]::GetDirectoryName($publishedInf) -ine $systemInf) {
        throw "Windows 返回了意外的 OEM INF 路径：$publishedInf"
    }
    $storeInf = [SnugPnpInstaller]::GetStoreInf($publishedInf)
    $storeDirectory = [IO.Path]::GetDirectoryName($storeInf)
    foreach ($name in @('VirtualDisplayDriver.inf', 'VirtualDisplayDriver.cat', 'VirtualDisplayDriver.dll')) {
        if ((Get-Sha256 (Join-Path $storeDirectory $name)) -ine $manifest.files.PSObject.Properties[$name].Value) {
            throw "驱动存储中的文件与当前包不同：$name"
        }
    }

    if ($instance -and $currentVersion -and [version]$currentVersion -eq $version -and $currentInf -ine $publishedName) {
        throw '已安装相同版本的不同驱动包。请使用带有递增内部版本的 Snug 驱动包。'
    }
    $presentAgain = @(Get-TargetDevice -PresentOnly)
    $allAgain = @(Get-TargetDevice)
    if ($allAgain.Count -ne $all.Count -or $presentAgain.Count -ne $present.Count -or
        ($instance -and ($presentAgain[0].InstanceId -ine $instance -or
            (Get-TargetProperty $instance 'DEVPKEY_Device_DriverInfPath') -ine $currentInf -or
            (Get-TargetProperty $instance 'DEVPKEY_Device_DriverVersion') -cne $currentVersion -or
            (Get-TargetProperty $instance 'DEVPKEY_Device_DriverDate') -ne $currentDate))) {
        throw '安装准备期间目标设备发生变化，请重新尝试。'
    }
    if ($instance -and $currentInf -ieq $publishedName -and $presentAgain[0].Status -eq 'OK' -and
        (Test-RunningPackage $manifest.driverVersion $manifest.files.'VirtualDisplayDriver.dll')) {
        Write-Host "Snug 驱动 $version 已就绪（$publishedName）。"
        return
    }

    $result = [SnugPnpInstaller]::Install($publishedInf, $instance, $version)
    if ($result.NeedsReboot) { throw 'Windows 要求重启后才能完成驱动安装。请重启后再次检查。' }
    $timer = [Diagnostics.Stopwatch]::StartNew()
    do {
        $after = @(Get-TargetDevice -PresentOnly)
        if ($after.Count -eq 1 -and $after[0].InstanceId -ieq $result.InstanceId -and $after[0].Status -eq 'OK' -and
            (Get-TargetProperty $result.InstanceId 'DEVPKEY_Device_DriverInfPath') -ieq $publishedName -and
            (Get-TargetProperty $result.InstanceId 'DEVPKEY_Device_DriverVersion') -ceq $manifest.driverVersion -and
            (Test-RunningPackage $manifest.driverVersion $manifest.files.'VirtualDisplayDriver.dll')) {
            Write-Host "Snug 驱动 $version 已安装并上线（$publishedName）。"
            return
        }
        Start-Sleep -Milliseconds 300
    } while ($timer.Elapsed.TotalSeconds -lt 15)
    throw 'Windows 已绑定驱动。等待期间未确认设备和驱动进程均已就绪，请检查设备状态后再试。'
}

try {
    switch ($Action) {
        'Status' {
            foreach ($device in @(Get-TargetDevice -PresentOnly)) {
                [pscustomobject]@{
                    InstanceId = $device.InstanceId
                    Status = $device.Status
                    DriverVersion = Get-TargetProperty $device.InstanceId 'DEVPKEY_Device_DriverVersion'
                    DriverInf = Get-TargetProperty $device.InstanceId 'DEVPKEY_Device_DriverInfPath'
                }
            }
        }
        'Uninstall' {
            throw '请在 Windows 设备管理器中确认并卸载目标虚拟显示设备。Snug 不自动卸载可能与其他应用共享的驱动。'
        }
        'Install' {
            Assert-InstallContext
            $mutex = [Threading.Mutex]::new($false, 'Global\SnugVirtualDisplayDriverInstall')
            try {
                $acquired = $false
                try { $acquired = $mutex.WaitOne(0) }
                catch [Threading.AbandonedMutexException] { $acquired = $true }
                if (-not $acquired) { throw '其他 Snug 进程正在安装驱动。' }
                try { Install-BundledPackage }
                finally { $mutex.ReleaseMutex() }
            } finally { $mutex.Dispose() }
        }
    }
    exit 0
} catch {
    Write-Error -ErrorAction Continue $_.Exception.Message
    exit 1
}
