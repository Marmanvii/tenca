param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$IssFile,
    [string]$IconFile,
    [string]$SourceDir,
    [string]$OutDir,
    [string]$CertificateBase64,
    [string]$CertificatePassword,
    [string]$TimestampUrl
)

$ErrorActionPreference = "Stop"

$root = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot ".."))
if ([string]::IsNullOrWhiteSpace($IssFile)) { $IssFile = Join-Path $root "packaging\windows\tenca.iss" }
if ([string]::IsNullOrWhiteSpace($IconFile)) { $IconFile = Join-Path $root "assets\AppIcon.ico" }
if ([string]::IsNullOrWhiteSpace($SourceDir)) { $SourceDir = Join-Path $root "dist\windows\Tenca" }
if ([string]::IsNullOrWhiteSpace($OutDir)) { $OutDir = Join-Path $root "out" }
if ([string]::IsNullOrEmpty($CertificateBase64)) { $CertificateBase64 = $env:WINDOWS_CERTIFICATE_P12 }
if ([string]::IsNullOrEmpty($CertificatePassword)) { $CertificatePassword = $env:WINDOWS_CERTIFICATE_PASSWORD }
if ([string]::IsNullOrEmpty($TimestampUrl)) { $TimestampUrl = $env:WINDOWS_TIMESTAMP_URL }
if ([string]::IsNullOrWhiteSpace($TimestampUrl)) { $TimestampUrl = "http://timestamp.digicert.com" }

$IssFile = [IO.Path]::GetFullPath($IssFile)
$IconFile = [IO.Path]::GetFullPath($IconFile)
$SourceDir = [IO.Path]::GetFullPath($SourceDir)
$OutDir = [IO.Path]::GetFullPath($OutDir)
$exe = Join-Path $SourceDir "tenca.exe"
$uv = Join-Path $SourceDir "uv.exe"
foreach ($path in @($IssFile, $IconFile, $exe, $uv)) {
    if (!(Test-Path -LiteralPath $path)) { throw "missing Windows installer input: $path" }
}
if ($Version -notmatch '^\d+\.\d+\.\d+(\.\d+)?$') {
    throw "invalid Windows installer version: $Version"
}
$version4 = if ($Version -match '^\d+\.\d+\.\d+$') { "$Version.0" } else { $Version }

function Find-Iscc {
    $candidates = @()
    $command = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($command) { $candidates += $command.Source }
    if (${env:ProgramFiles(x86)}) {
        $candidates += (Join-Path ${env:ProgramFiles(x86)} "Inno Setup 6\ISCC.exe")
    }
    if ($env:ProgramFiles) {
        $candidates += (Join-Path $env:ProgramFiles "Inno Setup 6\ISCC.exe")
    }
    if ($env:LOCALAPPDATA) {
        $candidates += (Join-Path $env:LOCALAPPDATA "Programs\Inno Setup 6\ISCC.exe")
    }
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath $candidate)) { return $candidate }
    }
    throw "Inno Setup 6 (ISCC.exe) is required to build the Windows installer"
}

function Find-SignTool {
    $command = Get-Command signtool.exe -ErrorAction SilentlyContinue
    if ($command) { return $command.Source }
    $roots = @()
    if (${env:ProgramFiles(x86)}) {
        $roots += (Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin")
    }
    if ($env:ProgramFiles) {
        $roots += (Join-Path $env:ProgramFiles "Windows Kits\10\bin")
    }
    foreach ($root in $roots) {
        if (!(Test-Path -LiteralPath $root)) { continue }
        $versions = Get-ChildItem -LiteralPath $root -Directory | Sort-Object Name -Descending
        foreach ($version in $versions) {
            $candidate = Join-Path $version.FullName "x64\signtool.exe"
            if (Test-Path -LiteralPath $candidate) { return $candidate }
        }
    }
    throw "signtool.exe from the Windows SDK is required to sign the Windows build"
}

function Quote-ProcessArgument([string]$Value) {
    if ($Value -notmatch '[\s"]') { return $Value }
    return '"' + ($Value -replace '"', '\"') + '"'
}

function Invoke-Iscc([string]$Compiler, [string[]]$Arguments) {
    $commandLine = ($Arguments | ForEach-Object { Quote-ProcessArgument $_ }) -join " "
    $process = New-Object System.Diagnostics.Process
    try {
        $process.StartInfo.FileName = $Compiler
        $process.StartInfo.Arguments = $commandLine
        $process.StartInfo.UseShellExecute = $false
        if (!$process.Start()) { throw "could not start Inno Setup" }
        $process.WaitForExit()
        return $process.ExitCode
    } finally {
        $process.Dispose()
    }
}

function Assert-Signature([string]$Path, [string]$Thumbprint, [string]$SignTool, [bool]$AllowUntrusted) {
    if ($AllowUntrusted) {
        $signature = Get-AuthenticodeSignature -LiteralPath $Path
        if (!$signature.SignerCertificate) { throw "Authenticode signature missing from $Path" }
        if ($signature.Status -eq "NotSigned" -or $signature.Status -eq "HashMismatch") {
            throw "$Path signature is $($signature.Status)"
        }
        if ($signature.SignerCertificate.Thumbprint -ne $Thumbprint) {
            throw "$Path was signed by an unexpected certificate"
        }
        return
    }
    & $SignTool verify /pa /v $Path
    if ($LASTEXITCODE -ne 0) { throw "signature verification failed for $Path" }
}

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$iscc = Find-Iscc
$signing = -not [string]::IsNullOrWhiteSpace($CertificateBase64)
$allowUntrusted = $env:WINDOWS_SIGN_ALLOW_UNTRUSTED -eq "1"
$tempFiles = @()
$importedThumbprint = $null
try {
    $signCommand = $null
    if ($signing) {
        $signtool = Find-SignTool
        if ($CertificatePassword) {
            $secure = ConvertTo-SecureString -String $CertificatePassword -AsPlainText -Force
        } else {
            $secure = New-Object System.Security.SecureString
        }
        $pfx = Join-Path ([IO.Path]::GetTempPath()) ("tenca-sign-" + [Guid]::NewGuid().ToString("N") + ".pfx")
        [IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($CertificateBase64))
        $tempFiles += $pfx
        $imported = Import-PfxCertificate -FilePath $pfx -Password $secure -CertStoreLocation Cert:\CurrentUser\My
        $certificate = @($imported) | Where-Object { $_.HasPrivateKey } | Select-Object -First 1
        if (!$certificate) { throw "the Windows signing certificate has no private key" }
        $importedThumbprint = $certificate.Thumbprint
        & $signtool sign /fd sha256 /sha1 $importedThumbprint /tr $TimestampUrl /td sha256 /d "Tenca" $exe
        if ($LASTEXITCODE -ne 0) { throw "failed to sign tenca.exe" }
        Assert-Signature $exe $importedThumbprint $signtool $allowUntrusted
        $signCommand = '$q{0}$q sign /fd sha256 /sha1 {1} /tr $q{2}$q /td sha256 /d $qTenca$q $f' -f $signtool, $importedThumbprint, $TimestampUrl
    } else {
        Write-Host "Windows signing certificate not configured; building an unsigned installer."
    }

    $template = [IO.File]::ReadAllText($IssFile)
    $signingLines = ""
    if ($signing) { $signingLines = "SignTool=tenca`r`nSignedUninstaller=yes" }
    $rendered = $template.
        Replace("__VERSION4__", $version4).
        Replace("__VERSION__", $Version).
        Replace("__SOURCE_DIR__", $SourceDir).
        Replace("__OUT_DIR__", $OutDir).
        Replace("__ICON__", $IconFile).
        Replace("__SIGNING__", $signingLines)
    if ($rendered -match "__[A-Z0-9_]+__") { throw "unreplaced placeholder in Inno Setup script" }
    $tempIss = Join-Path ([IO.Path]::GetTempPath()) ("tenca-setup-" + [Guid]::NewGuid().ToString("N") + ".iss")
    $tempFiles += $tempIss
    $rendered = ($rendered -replace "\r?\n", "`r`n")
    [IO.File]::WriteAllText($tempIss, $rendered, (New-Object System.Text.UTF8Encoding($true)))

    $isccArgs = @("/Q")
    if ($signing) { $isccArgs += "/Stenca=$signCommand" }
    $isccArgs += $tempIss
    $isccExit = Invoke-Iscc $iscc $isccArgs
    if ($isccExit -ne 0) { throw "Inno Setup failed with exit code $isccExit" }

    $setup = Join-Path $OutDir "Tenca-windows-x86_64-setup.exe"
    if (!(Test-Path -LiteralPath $setup)) { throw "Inno Setup did not write $setup" }
    if ($signing) {
        Assert-Signature $setup $importedThumbprint $signtool $allowUntrusted
        Write-Host "signed tenca.exe and the installer with Authenticode"
    } else {
        Write-Host "built unsigned installer: $setup"
    }
} finally {
    foreach ($file in $tempFiles) {
        Remove-Item -LiteralPath $file -Force -ErrorAction SilentlyContinue
    }
    if ($importedThumbprint) {
        Remove-Item -Path ("Cert:\CurrentUser\My\" + $importedThumbprint) -Force -ErrorAction SilentlyContinue
    }
}
