param(
    [Parameter(Mandatory = $true)][string]$Installer,
    [Parameter(Mandatory = $true)][string]$Version,
    [switch]$RequireSignature
)

$ErrorActionPreference = "Stop"
$installer = [IO.Path]::GetFullPath($Installer)
if (!(Test-Path -LiteralPath $installer)) { throw "missing installer: $installer" }

$tempRoot = Join-Path ([IO.Path]::GetTempPath()) ("tenca-installer-test-" + [Guid]::NewGuid().ToString("N"))
$installDir = Join-Path $tempRoot "Tenca App"
$startMenu = Join-Path ([Environment]::GetFolderPath("Programs")) "Tenca.lnk"
$desktop = Join-Path ([Environment]::GetFolderPath("Desktop")) "Tenca.lnk"
$uninstallKeyRoot = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall"

function Wait-Until([scriptblock]$Condition, [string]$Description, [int]$Seconds = 30) {
    $deadline = (Get-Date).AddSeconds($Seconds)
    while ((Get-Date) -lt $deadline) {
        if (& $Condition) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "timed out waiting for $Description"
}

function Find-TencaUninstallKey {
    if (!(Test-Path -LiteralPath $uninstallKeyRoot)) { return $null }
    Get-ChildItem -LiteralPath $uninstallKeyRoot | ForEach-Object {
        $props = Get-ItemProperty -LiteralPath $_.PSPath
        if ($props.DisplayName -eq "Tenca") { $props }
    } | Select-Object -First 1
}

try {
    New-Item -ItemType Directory -Path $tempRoot -Force | Out-Null

    if ($RequireSignature) {
        foreach ($path in @($installer)) {
            $signature = Get-AuthenticodeSignature -LiteralPath $path
            if (!$signature.SignerCertificate -or $signature.Status -in @("NotSigned", "HashMismatch")) {
                throw "$path is not validly signed ($($signature.Status))"
            }
        }
    }

    $install = Start-Process -FilePath $installer -Wait -PassThru -ArgumentList (
        '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /DIR="' + $installDir + '"'
    )
    if ($install.ExitCode -ne 0) { throw "installer exited with code $($install.ExitCode)" }

    $exe = Join-Path $installDir "tenca.exe"
    $uv = Join-Path $installDir "uv.exe"
    $uninstaller = Join-Path $installDir "unins000.exe"
    foreach ($path in @($exe, $uv, $uninstaller)) {
        if (!(Test-Path -LiteralPath $path)) { throw "installer did not create $path" }
    }

    if ($RequireSignature) {
        foreach ($path in @($exe, $uninstaller)) {
            $signature = Get-AuthenticodeSignature -LiteralPath $path
            if (!$signature.SignerCertificate -or $signature.Status -in @("NotSigned", "HashMismatch")) {
                throw "$path is not validly signed ($($signature.Status))"
            }
        }
    }

    $info = (Get-Item -LiteralPath $exe).VersionInfo
    if ($info.ProductName -ne "Tenca" -or $info.CompanyName -ne "Marmanvii") {
        throw "tenca.exe version resources were not embedded"
    }

    $shell = New-Object -ComObject WScript.Shell
    foreach ($shortcut in @($startMenu, $desktop)) {
        if (!(Test-Path -LiteralPath $shortcut)) { throw "installer did not create $shortcut" }
        $target = $shell.CreateShortcut($shortcut).TargetPath
        if ($target -ne $exe) { throw "$shortcut points to $target instead of $exe" }
    }

    $entry = Find-TencaUninstallKey
    if (!$entry) { throw "installer did not register Tenca in Installed apps" }
    if ($entry.DisplayVersion -ne $Version) {
        throw "Installed apps shows version $($entry.DisplayVersion), expected $Version"
    }
    if (!$entry.UninstallString -or $entry.UninstallString -notmatch "unins000\.exe") {
        throw "uninstall entry does not point to unins000.exe"
    }
    if ($entry.InstallLocation -and $entry.InstallLocation.TrimEnd("\") -ne $installDir.TrimEnd("\")) {
        throw "uninstall entry install location is $($entry.InstallLocation), expected $installDir"
    }

    $uninstall = Start-Process -FilePath $uninstaller -Wait -PassThru -ArgumentList (
        "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART"
    )
    if ($uninstall.ExitCode -ne 0) { throw "uninstaller exited with code $($uninstall.ExitCode)" }

    Wait-Until { !(Test-Path -LiteralPath $exe) } "tenca.exe removal"
    Wait-Until { !(Test-Path -LiteralPath $uv) } "uv.exe removal"
    Wait-Until { !(Test-Path -LiteralPath $startMenu) } "Start Menu shortcut removal"
    Wait-Until { !(Test-Path -LiteralPath $desktop) } "desktop shortcut removal"
    Wait-Until { !(Find-TencaUninstallKey) } "Installed apps entry removal"
    Wait-Until { !(Test-Path -LiteralPath $installDir) } "install folder removal"
    Write-Host "Windows installer install/uninstall test passed"
} finally {
    Remove-Item -LiteralPath $startMenu -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $desktop -Force -ErrorAction SilentlyContinue
    $entry = Find-TencaUninstallKey
    if ($entry) { Remove-Item -LiteralPath $entry.PSPath -Recurse -Force -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $tempRoot -Recurse -Force -ErrorAction SilentlyContinue
}
