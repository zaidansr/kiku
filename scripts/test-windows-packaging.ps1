<#
.SYNOPSIS
Automated verification suite for KotoBar Windows x64 offline CPU-first packaging,
validation, Start KotoBar.cmd launch safety, optional GPU support, and build.cmd CLI.

.DESCRIPTION
Runs inside a unique verified child directory created under WorkRoot (default:
C:\KotoBar\work\phase1-setup) without deleting or modifying caller files in WorkRoot,
without modifying the original demo bundle, without installing anything, without
launching the GUI or capturing audio, and without touching %LOCALAPPDATA%\Kiku.
#>
[CmdletBinding()]
param(
    [string]$DemoBundle = 'C:\KotoBar\work\demo-unpacked\KotoBar-Windows-x64-beta',
    [string]$WorkRoot = 'C:\KotoBar\work\phase1-setup',
    [string]$CpuRuntime = 'C:\KotoBar\work\windows-runtime\cpu\Release',
    [string]$GpuRuntime = 'C:\KotoBar\work\gpu\Release',
    [string]$VisualCppRedist = '',
    [switch]$KeepArtifacts
)

$ErrorActionPreference = 'Stop'

$RepoRoot = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$PackageScript = Join-Path $PSScriptRoot 'package-windows.ps1'
$ValidateScript = Join-Path $PSScriptRoot 'validate-windows-package.ps1'
$BuildCmd = Join-Path $RepoRoot 'build.cmd'

$passed = 0
$failed = 0
$results = New-Object System.Collections.Generic.List[string]

function Resolve-CallerPath {
    param([Parameter(Mandatory = $true)][string]$Path)
    $provider = $null
    $drive = $null
    $resolved = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Path, [ref]$provider, [ref]$drive)
    if ($null -eq $provider -or $provider.Name -ne 'FileSystem') {
        throw "Path must resolve to a local filesystem location: $Path"
    }
    $full = [System.IO.Path]::GetFullPath($resolved)
    $root = [System.IO.Path]::GetPathRoot($full)
    if ($full.Length -gt $root.Length) {
        $full = $full.TrimEnd('\', '/')
    }
    return $full
}

function Run-Test {
    param(
        [Parameter(Mandatory = $true)][string]$Name,
        [Parameter(Mandatory = $true)][scriptblock]$Body
    )
    Write-Host "[RUN ] $Name"
    try {
        & $Body
        $script:passed++
        $script:results.Add("PASS: $Name")
        Write-Host "[PASS] $Name"
    } catch {
        $script:failed++
        $msg = $_.Exception.Message
        $script:results.Add("FAIL: $Name -- $msg")
        Write-Host "[FAIL] $Name"
        Write-Host "       $msg"
    }
}

function Assert-True {
    param([bool]$Condition, [string]$Message)
    if (-not $Condition) { throw "Assertion failed: $Message" }
}

function Invoke-Process {
    param(
        [Parameter(Mandatory = $true)][string]$FileName,
        [Parameter(Mandatory = $true)][string]$Arguments,
        [hashtable]$EnvOverrides = @{},
        [string]$WorkingDirectory = ''
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FileName
    $psi.Arguments = $Arguments
    if (-not [string]::IsNullOrWhiteSpace($WorkingDirectory)) {
        $psi.WorkingDirectory = $WorkingDirectory
    }
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    foreach ($k in $EnvOverrides.Keys) {
        if ($null -eq $EnvOverrides[$k]) {
            $psi.EnvironmentVariables.Remove($k)
        } else {
            $psi.EnvironmentVariables[$k] = [string]$EnvOverrides[$k]
        }
    }
    $p = [System.Diagnostics.Process]::Start($psi)
    $out = $p.StandardOutput.ReadToEnd()
    $err = $p.StandardError.ReadToEnd()
    $p.WaitForExit()
    return @{
        ExitCode = $p.ExitCode
        StdOut   = $out
        StdErr   = $err
        Combined = ($out + "`n" + $err).Trim()
    }
}

function Invoke-PsFile {
    param([string]$ScriptPath, [string[]]$ArgsList, [string]$WorkingDirectory = '')
    $quoted = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', ('"' + $ScriptPath + '"'))
    foreach ($a in $ArgsList) {
        if ($a -match '[\s&()\[\]]') {
            $quoted += ('"' + $a + '"')
        } else {
            $quoted += $a
        }
    }
    return Invoke-Process -FileName 'powershell.exe' -Arguments ($quoted -join ' ') -WorkingDirectory $WorkingDirectory
}

$DemoBundle = Resolve-CallerPath $DemoBundle
$WorkRoot = Resolve-CallerPath $WorkRoot
if (-not [string]::IsNullOrWhiteSpace($CpuRuntime)) { $CpuRuntime = Resolve-CallerPath $CpuRuntime }
if (-not [string]::IsNullOrWhiteSpace($GpuRuntime)) { $GpuRuntime = Resolve-CallerPath $GpuRuntime }
if (-not [string]::IsNullOrWhiteSpace($VisualCppRedist)) { $VisualCppRedist = Resolve-CallerPath $VisualCppRedist }

if (-not (Test-Path -LiteralPath $DemoBundle -PathType Container)) {
    throw "Demo bundle not found: $DemoBundle"
}

# Resolve VS VC143 redist if not passed explicitly
if ([string]::IsNullOrWhiteSpace($VisualCppRedist)) {
    $vsMsvc = Get-ChildItem -Path 'C:\Program Files (x86)\Microsoft Visual Studio\*\*\VC\Redist\MSVC\*\x64' -Directory -ErrorAction SilentlyContinue |
        Sort-Object FullName -Descending | Select-Object -First 1
    if ($vsMsvc) { $VisualCppRedist = $vsMsvc.FullName }
}

# Never delete caller WorkRoot; create a unique self-owned child directory with a verified sentinel
if (Test-Path -LiteralPath $WorkRoot -PathType Leaf) {
    throw "WorkRoot points to an existing file, not a directory: $WorkRoot"
}
[System.IO.Directory]::CreateDirectory($WorkRoot) | Out-Null
$workRootFull = (Get-Item -LiteralPath $WorkRoot).FullName

$runId = 'kotobar-pkg-test-' + [DateTime]::UtcNow.ToString('yyyyMMdd-HHmmss') + '-' + [Guid]::NewGuid().ToString('N').Substring(0, 8)
$runRoot = Join-Path $workRootFull $runId
if (Test-Path -LiteralPath $runRoot) {
    throw "Refusing to reuse existing run directory: $runRoot"
}
[System.IO.Directory]::CreateDirectory($runRoot) | Out-Null
$runRootFull = (Get-Item -LiteralPath $runRoot).FullName
$runSentinel = Join-Path $runRootFull '.kotobar-test-run-sentinel'
$sentinelToken = "kotobar-test-run:${runId}:${PID}"
[System.IO.File]::WriteAllText($runSentinel, $sentinelToken, [System.Text.Encoding]::ASCII)

# Snapshot demo bundle metadata before tests to prove originals are never modified
$demoSnapshotBefore = (Get-ChildItem -LiteralPath $DemoBundle -File -Recurse | Sort-Object FullName |
    ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }) -join "`n"

$legacyOut = Join-Path $runRootFull 'KotoBar (Legacy Test) & Spaces\KotoBar-Windows-x64-beta'
$localParent = Join-Path $runRootFull 'KotoBar Local Build (Spaces) & Test'
$localOut = Join-Path $localParent 'KotoBar-Windows-x64-beta'
$localZip = Join-Path $localParent 'KotoBar-Windows-x64-beta.zip'

# Test 1: Legacy 4-argument positional CLI (explicit PreparedApp, CpuRuntime, VisualCppRedist, Destination) into path with spaces/parens/&
Run-Test 'Legacy positional 4-arg CLI packaging into path with spaces, parens, and ampersand' {
    Assert-True (Test-Path -LiteralPath $CpuRuntime -PathType Container) "CpuRuntime missing: $CpuRuntime"
    Assert-True (-not [string]::IsNullOrWhiteSpace($VisualCppRedist)) 'VisualCppRedist not found for legacy CLI test'

    $r = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        $DemoBundle,
        $CpuRuntime,
        $VisualCppRedist,
        $legacyOut
    )
    Assert-True ($r.ExitCode -eq 0) "package-windows.ps1 failed: $($r.Combined)"

    $files = @(Get-ChildItem -LiteralPath $legacyOut -File -Recurse)
    Assert-True ($files.Count -eq 51) "Expected 51 files in CPU package, got $($files.Count)"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $legacyOut 'app\kernel-cache'))) 'kernel-cache must not be copied'
    foreach ($notice in @('licenses\COMPONENTS.md', 'licenses\Meanings.md', 'licenses\Silero-LICENSE', 'licenses\Whisper-LICENSE', 'app\AUTHORS', 'app\BSD', 'app\COPYING', 'translator\LICENSE', 'translator\model\LICENSE')) {
        Assert-True (Test-Path -LiteralPath (Join-Path $legacyOut $notice) -PathType Leaf) "Missing notice: $notice"
    }
    $val = Invoke-PsFile -ScriptPath $ValidateScript -ArgsList @('-Path', $legacyOut)
    Assert-True ($val.ExitCode -eq 0) "Validator failed: $($val.Combined)"
}

# Test 2: Existing data preservation, no -Force overwrite, preflight ZIP/SHA256SUMS collision refusal, and ancestor guard
Run-Test 'Preflight refuses existing Destination/ZIP/SHA256SUMS, rejects -Force, and preserves existing data' {
    # 2a. Existing directory containing unrelated file is rejected and preserved
    $existingDir = Join-Path $runRootFull 'Existing-Unrelated-Dir'
    [System.IO.Directory]::CreateDirectory($existingDir) | Out-Null
    $keepFile = Join-Path $existingDir 'keep.txt'
    [System.IO.File]::WriteAllText($keepFile, 'do-not-delete')

    $r = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $existingDir
    )
    Assert-True ($r.ExitCode -ne 0) 'Expected non-zero exit when Destination already exists'
    Assert-True ($r.Combined -match 'Choose a new, empty output path') "Expected actionable message, got: $($r.Combined)"
    Assert-True ((Get-Content -LiteralPath $keepFile -Raw) -eq 'do-not-delete') 'Existing file in Destination was modified or deleted'
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $existingDir 'app'))) 'No files should be written into existing Destination'

    # 2b. -Force parameter is removed and cannot destroy existing Destination
    $rForce = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $existingDir,
        '-Force'
    )
    Assert-True ($rForce.ExitCode -ne 0) 'Expected -Force to be rejected'
    Assert-True ((Get-Content -LiteralPath $keepFile -Raw) -eq 'do-not-delete') 'Passing -Force must not modify or delete existing files'

    # 2c. Existing unrelated regular file at Destination is rejected and preserved
    $existingFileDest = Join-Path $runRootFull 'existing-file.txt'
    [System.IO.File]::WriteAllText($existingFileDest, 'unrelated-file')
    $rFile = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $existingFileDest
    )
    Assert-True ($rFile.ExitCode -ne 0) 'Expected non-zero exit when Destination is an existing file'
    Assert-True ((Get-Content -LiteralPath $existingFileDest -Raw) -eq 'unrelated-file') 'Existing file at Destination was modified'

    # 2d. Existing ZipPath fails in preflight BEFORE creating Destination
    $zipColDir = Join-Path $runRootFull 'Zip-Collision-Check'
    [System.IO.Directory]::CreateDirectory($zipColDir) | Out-Null
    $existingZip = Join-Path $zipColDir 'existing.zip'
    [System.IO.File]::WriteAllText($existingZip, 'existing-zip-data')
    $freshDestForZipCol = Join-Path $zipColDir 'fresh-dest'
    $rZipCol = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $freshDestForZipCol,
        '-ZipPath', $existingZip
    )
    Assert-True ($rZipCol.ExitCode -ne 0) 'Expected preflight failure when ZipPath already exists'
    Assert-True (-not (Test-Path -LiteralPath $freshDestForZipCol)) 'Destination must not be created when ZipPath collides'
    Assert-True ((Get-Content -LiteralPath $existingZip -Raw) -eq 'existing-zip-data') 'Existing ZipPath file was modified'

    # 2e. Pre-existing shared SHA256SUMS.txt fails in preflight BEFORE any write and is never overwritten
    $sumColDir = Join-Path $runRootFull 'Shared-Checksum-Check'
    [System.IO.Directory]::CreateDirectory($sumColDir) | Out-Null
    $sharedSum = Join-Path $sumColDir 'SHA256SUMS.txt'
    [System.IO.File]::WriteAllText($sharedSum, "deadbeef  other-release.zip`n")
    $freshDestForSumCol = Join-Path $sumColDir 'fresh-dest'
    $freshZipForSumCol = Join-Path $sumColDir 'new-release.zip'
    $rSumCol = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $freshDestForSumCol,
        '-ZipPath', $freshZipForSumCol
    )
    Assert-True ($rSumCol.ExitCode -ne 0) 'Expected preflight failure when SHA256SUMS.txt already exists'
    Assert-True ($rSumCol.Combined -match 'SHA256SUMS\.txt') "Expected SHA256SUMS collision message, got: $($rSumCol.Combined)"
    Assert-True (-not (Test-Path -LiteralPath $freshDestForSumCol)) 'Destination must not be created when SHA256SUMS.txt already exists'
    Assert-True (-not (Test-Path -LiteralPath $freshZipForSumCol)) 'ZipPath must not be created when SHA256SUMS.txt already exists'
    Assert-True ((Get-Content -LiteralPath $sharedSum -Raw) -eq "deadbeef  other-release.zip`n") 'Shared SHA256SUMS.txt was modified!'

    # 2f. Ancestor of repo is refused
    $repoParent = Split-Path -Parent $RepoRoot
    $rAnc = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-Destination', $repoParent
    )
    Assert-True ($rAnc.ExitCode -ne 0) 'Expected refusal when Destination is an ancestor of RepoRoot'
    Assert-True ($rAnc.Combined -match 'Refusing to package') "Expected ancestor refusal message, got: $($rAnc.Combined)"
}

# Test 3: Easy local packaging (-UseLocalBuild) via relative paths against PowerShell $PWD + ZIP + SHA256 + offline translator
Run-Test 'Local build packaging (-UseLocalBuild) with relative PowerShell $PWD paths + ZIP + SHA256 + translator' {
    $repoApp = Join-Path $RepoRoot 'target\release\kotobar.exe'
    $repoTr = Join-Path $RepoRoot 'translator\target\release\kotobar_translate.exe'
    Assert-True (Test-Path -LiteralPath $repoApp -PathType Leaf) "Missing local build $repoApp"
    Assert-True (Test-Path -LiteralPath $repoTr -PathType Leaf) "Missing local build $repoTr"

    [System.IO.Directory]::CreateDirectory($localParent) | Out-Null

    # Invoke from a different process WorkingDirectory ($runRootFull), then Set-Location to $localParent
    # so PowerShell $PWD differs from .NET [Environment]::CurrentDirectory, and pass relative Destination/ZipPath
    $psCmd = "& { Set-Location -LiteralPath '$($localParent.Replace("'", "''"))'; & '$($PackageScript.Replace("'", "''"))' -PreparedApp '$($DemoBundle.Replace("'", "''"))' -UseLocalBuild -Destination '.\KotoBar-Windows-x64-beta' -ZipPath '.\KotoBar-Windows-x64-beta.zip' }"
    $encoded = [Convert]::ToBase64String([System.Text.Encoding]::Unicode.GetBytes($psCmd))
    $r = Invoke-Process -FileName 'powershell.exe' -Arguments "-NoProfile -ExecutionPolicy Bypass -EncodedCommand $encoded" -WorkingDirectory $runRootFull
    Assert-True ($r.ExitCode -eq 0) "Local build packaging failed: $($r.Combined)"
    Assert-True (Test-Path -LiteralPath $localOut -PathType Container) "Relative Destination did not resolve against PowerShell `$PWD: $localOut"
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $runRootFull 'KotoBar-Windows-x64-beta'))) 'Relative Destination wrongly resolved against .NET CurrentDirectory instead of PowerShell $PWD'

    $hSrcApp = (Get-FileHash -LiteralPath $repoApp -Algorithm SHA256).Hash
    $hDstApp = (Get-FileHash -LiteralPath (Join-Path $localOut 'app\kotobar.exe') -Algorithm SHA256).Hash
    Assert-True ($hSrcApp -eq $hDstApp) 'Packaged app\kotobar.exe does not match target\release\kotobar.exe'

    $hSrcTr = (Get-FileHash -LiteralPath $repoTr -Algorithm SHA256).Hash
    $hDstTr = (Get-FileHash -LiteralPath (Join-Path $localOut 'translator\kotobar_pool.exe') -Algorithm SHA256).Hash
    Assert-True ($hSrcTr -eq $hDstTr) 'Packaged translator\kotobar_pool.exe does not match translator\target\release\kotobar_translate.exe'

    Assert-True (Test-Path -LiteralPath $localZip -PathType Leaf) 'ZIP file was not created'
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $z = [System.IO.Compression.ZipFile]::OpenRead($localZip)
    try {
        Assert-True ($z.Entries.Count -eq 51) "Expected 51 ZIP entries, got $($z.Entries.Count)"
        $names = @($z.Entries | ForEach-Object { $_.FullName })
        Assert-True (($names | Select-Object -Unique).Count -eq 51) 'Duplicate entries found in ZIP'
        foreach ($n in $names) {
            Assert-True ($n.StartsWith('KotoBar-Windows-x64-beta/')) "Unexpected ZIP entry prefix: $n"
        }
    } finally {
        $z.Dispose()
    }

    $sumPath = Join-Path (Split-Path -Parent $localZip) 'SHA256SUMS.txt'
    Assert-True (Test-Path -LiteralPath $sumPath -PathType Leaf) 'SHA256SUMS.txt was not created'
    $expectedHash = (Get-FileHash -LiteralPath $localZip -Algorithm SHA256).Hash.ToLowerInvariant()
    $sumContent = (Get-Content -LiteralPath $sumPath -Raw).Trim()
    Assert-True ($sumContent -eq "$expectedHash  KotoBar-Windows-x64-beta.zip") "SHA256SUMS mismatch: $sumContent"

    # Run offline translator self-test directly from the spaced/ampersand path (no audio, no GUI)
    $trExe = Join-Path $localOut 'translator\kotobar_pool.exe'
    $trRes = Invoke-Process -FileName $trExe -Arguments '--test'
    Assert-True ($trRes.ExitCode -eq 0) "Offline translator --test failed in spaced path: $($trRes.Combined)"
    Assert-True ($trRes.StdOut -match 'init ') "Unexpected translator --test output: $($trRes.StdOut)"
}

# Test 4: Start KotoBar.cmd preflight, missing asset error, unextracted ZIP hint, wrong arch, and stub launch with spaces/parens/&
Run-Test 'Start KotoBar.cmd preflight, actionable errors, and non-admin spaced-path launch' {
    $launcher = Join-Path $localOut 'Start KotoBar.cmd'

    # 4a. --preflight succeeds in spaced/paren/ampersand path
    $okRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $launcher + '" --preflight"') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($okRes.ExitCode -eq 0) "Start KotoBar.cmd --preflight failed: $($okRes.Combined)"
    Assert-True ($okRes.StdOut -match 'KotoBar preflight OK') "Unexpected preflight output: $($okRes.StdOut)"

    # 4b. Wrong architecture rejected with clear message
    $armRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $launcher + '" --check"') -EnvOverrides @{
        KOTOBAR_NO_PAUSE          = '1'
        PROCESSOR_ARCHITECTURE = 'ARM64'
        PROCESSOR_ARCHITEW6432 = ''
    }
    Assert-True ($armRes.ExitCode -ne 0) 'Expected non-zero exit on non-x64 architecture'
    Assert-True ($armRes.Combined -match 'Intel or AMD') "Expected x64 requirement message, got: $($armRes.Combined)"

    # 4c. Simulated unextracted ZIP temp folder triggers Extract All guidance
    $zipSimDir = Join-Path $runRootFull 'FakeTemp\Temp\Temp1_KotoBar-Windows-x64-beta.zip'
    [System.IO.Directory]::CreateDirectory($zipSimDir) | Out-Null
    $zipSimLauncher = Join-Path $zipSimDir 'Start KotoBar.cmd'
    Copy-Item -LiteralPath $launcher -Destination $zipSimLauncher
    $zipRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $zipSimLauncher + '" --check"') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($zipRes.ExitCode -ne 0) 'Expected failure when launched from simulated unextracted ZIP'
    Assert-True ($zipRes.Combined -match 'Extract All') "Expected Extract All guidance, got: $($zipRes.Combined)"
    Assert-True ($zipRes.Combined -match 'app\\kotobar\.exe') "Expected missing file listing, got: $($zipRes.Combined)"

    # 4d. Stub launch: missing optional files allow degraded normal launch while --check stays strict; missing core fails both
    $stubDir = Join-Path $runRootFull 'Stub Launch (Beta) & Spaces'
    [System.IO.Directory]::CreateDirectory((Join-Path $stubDir 'app')) | Out-Null
    [System.IO.Directory]::CreateDirectory((Join-Path $stubDir 'translator\model')) | Out-Null
    Copy-Item -LiteralPath $launcher -Destination (Join-Path $stubDir 'Start KotoBar.cmd')
    foreach ($rel in @(
        'app\sys.dic', 'app\matrix.bin',
        'app\whisper.dll', 'app\ggml.dll', 'app\ggml-base.dll', 'app\ggml-cpu.dll',
        'app\vcruntime140.dll', 'app\msvcp140.dll', 'app\vcomp140.dll',
        'translator\kotobar_pool.exe', 'translator\onnxruntime-1.20.1.dll',
        'translator\model\config.json', 'translator\model\encoder_model_quantized.onnx',
        'translator\model\start.onnx', 'translator\model\head.bin',
        'translator\model\source.spm', 'translator\model\vocab.json'
    )) {
        [System.IO.File]::WriteAllText((Join-Path $stubDir $rel), 'stub')
    }
    # Copy cmd.exe as harmless stub app\kotobar.exe (does not open GUI or capture audio)
    Copy-Item -LiteralPath (Join-Path $env:SystemRoot 'System32\cmd.exe') -Destination (Join-Path $stubDir 'app\kotobar.exe')

    # Optional files missing (ggml-small-q5_1.bin, silero.bin, translator\model\step.onnx):
    # --check MUST remain strict and report all missing optional files
    $missRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + (Join-Path $stubDir 'Start KotoBar.cmd') + '" --check"') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($missRes.ExitCode -ne 0) 'Expected --check failure when optional speech/VAD/translator files are missing'
    Assert-True ($missRes.Combined -match 'app\\ggml-small-q5_1\.bin') "Expected missing speech model in --check output: $($missRes.Combined)"
    Assert-True ($missRes.Combined -match 'app\\silero\.bin') "Expected missing VAD model in --check output: $($missRes.Combined)"
    Assert-True ($missRes.Combined -match 'translator\\model\\step\.onnx') "Expected missing step.onnx in --check output: $($missRes.Combined)"
    Assert-True ($missRes.Combined -match 'Keep Start KotoBar\.cmd') "Expected actionable guidance: $($missRes.Combined)"

    # Normal launch with missing optional speech/VAD/translation files MUST succeed in degraded mode
    $degradedMarker = Join-Path $stubDir 'degraded_ok.txt'
    $degRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + (Join-Path $stubDir 'Start KotoBar.cmd') + '" /c "echo DEGRADED_OK > degraded_ok.txt""') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($degRes.ExitCode -eq 0) "Expected degraded normal launch to succeed: $($degRes.Combined)"
    Assert-True ($degRes.Combined -match 'degraded mode') "Expected degraded mode note in output: $($degRes.Combined)"
    $waited = 0
    while (-not (Test-Path -LiteralPath $degradedMarker) -and $waited -lt 40) {
        Start-Sleep -Milliseconds 100
        $waited++
    }
    Assert-True (Test-Path -LiteralPath $degradedMarker -PathType Leaf) 'Stub app\kotobar.exe did not launch in degraded mode when optional files were missing'
    Assert-True (((Get-Content -LiteralPath $degradedMarker -Raw).Trim()) -eq 'DEGRADED_OK') 'Unexpected degraded launch marker content'

    # Missing core required file (app\sys.dic) MUST block normal launch too
    Remove-Item -LiteralPath (Join-Path $stubDir 'app\sys.dic') -Force
    $blockedMarker = Join-Path $stubDir 'should_not_run.txt'
    $coreFailRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + (Join-Path $stubDir 'Start KotoBar.cmd') + '" /c "echo BAD > should_not_run.txt""') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($coreFailRes.ExitCode -ne 0) 'Expected normal launch failure when core file app\sys.dic is missing'
    Assert-True ($coreFailRes.Combined -match 'app\\sys\.dic') "Expected missing app\sys.dic in output: $($coreFailRes.Combined)"
    Assert-True (-not (Test-Path -LiteralPath $blockedMarker)) 'Stub app\kotobar.exe must not run when core file is missing'

    # Restore core + optional files and test full Start KotoBar.cmd --check + launch with CLI args
    [System.IO.File]::WriteAllText((Join-Path $stubDir 'app\sys.dic'), 'stub')
    [System.IO.File]::WriteAllText((Join-Path $stubDir 'app\ggml-small-q5_1.bin'), 'stub')
    [System.IO.File]::WriteAllText((Join-Path $stubDir 'app\silero.bin'), 'stub')
    [System.IO.File]::WriteAllText((Join-Path $stubDir 'translator\model\step.onnx'), 'stub')
    $fullChk = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + (Join-Path $stubDir 'Start KotoBar.cmd') + '" --check"') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($fullChk.ExitCode -eq 0) "Expected --check to pass after restoring all files: $($fullChk.Combined)"

    $markerFile = Join-Path $stubDir 'launch_ok.txt'
    $launchRes = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + (Join-Path $stubDir 'Start KotoBar.cmd') + '" /c "echo LAUNCH_OK > launch_ok.txt""') -EnvOverrides @{ KOTOBAR_NO_PAUSE = '1' }
    Assert-True ($launchRes.ExitCode -eq 0) "Start KotoBar.cmd launch failed: $($launchRes.Combined)"
    $waited = 0
    while (-not (Test-Path -LiteralPath $markerFile) -and $waited -lt 40) {
        Start-Sleep -Milliseconds 100
        $waited++
    }
    Assert-True (Test-Path -LiteralPath $markerFile -PathType Leaf) 'Stub app\kotobar.exe did not execute from path with spaces, parens, and ampersand'
    $markerText = (Get-Content -LiteralPath $markerFile -Raw).Trim()
    Assert-True ($markerText -eq 'LAUNCH_OK') "Unexpected launch marker content: '$markerText'"
}

# Test 5: Preflight rejects CUDA DLLs in CPU mode and leaves no partial destination
Run-Test 'Preflight rejects CUDA DLLs in -CpuRuntime before creating Destination' {
    if (-not (Test-Path -LiteralPath $GpuRuntime -PathType Container)) {
        Write-Host '  (skipped: GpuRuntime not present)'
        return
    }
    $badDest = Join-Path $runRootFull 'ShouldNotExist-CudaInCpu'
    $r = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-CpuRuntime', $GpuRuntime,
        '-Destination', $badDest
    )
    Assert-True ($r.ExitCode -ne 0) 'Expected preflight failure when passing GPU runtime to -CpuRuntime'
    Assert-True ($r.Combined -match 'CUDA-dependent') "Expected CUDA error message, got: $($r.Combined)"
    Assert-True (-not (Test-Path -LiteralPath $badDest)) 'Destination must not be created when preflight fails'
}

# Test 6: Validator catches corrupted assets, missing notices, and forbidden user/cache files
Run-Test 'Validator catches bad sys.dic size, missing notices, and forbidden files' {
    $mutDir = Join-Path $runRootFull 'Mutated Package Check'
    [System.IO.Directory]::CreateDirectory((Join-Path $mutDir 'app')) | Out-Null
    [System.IO.Directory]::CreateDirectory((Join-Path $mutDir 'translator\model')) | Out-Null
    [System.IO.Directory]::CreateDirectory((Join-Path $mutDir 'licenses')) | Out-Null
    # Copy only small files + real DLLs/exes, and deliberately put truncated sys.dic + forbidden files
    Copy-Item -LiteralPath (Join-Path $localOut 'Start KotoBar.cmd') -Destination $mutDir
    Copy-Item -LiteralPath (Join-Path $localOut 'READ ME FIRST.txt') -Destination $mutDir
    foreach ($f in Get-ChildItem -LiteralPath (Join-Path $localOut 'app') -File) {
        if ($f.Name -in @('sys.dic', 'matrix.bin', 'ggml-small-q5_1.bin')) {
            [System.IO.File]::WriteAllText((Join-Path $mutDir "app\$($f.Name)"), 'truncated')
        } else {
            Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $mutDir 'app')
        }
    }
    foreach ($f in Get-ChildItem -LiteralPath (Join-Path $localOut 'translator') -File) {
        Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $mutDir 'translator')
    }
    foreach ($f in Get-ChildItem -LiteralPath (Join-Path $localOut 'translator\model') -File) {
        [System.IO.File]::WriteAllText((Join-Path $mutDir "translator\model\$($f.Name)"), 'x')
    }
    foreach ($f in Get-ChildItem -LiteralPath (Join-Path $localOut 'licenses') -File) {
        if ($f.Name -ne 'Meanings.md') {
            Copy-Item -LiteralPath $f.FullName -Destination (Join-Path $mutDir 'licenses')
        }
    }
    [System.IO.Directory]::CreateDirectory((Join-Path $mutDir 'app\kernel-cache')) | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $mutDir 'app\Bookmarks.txt'), 'user-data')
    [System.IO.File]::WriteAllText((Join-Path $mutDir 'app\whisper-cli.exe'), 'stray')

    $val = Invoke-PsFile -ScriptPath $ValidateScript -ArgsList @('-Path', $mutDir)
    Assert-True ($val.ExitCode -ne 0) 'Expected validator failure on mutated package'
    Assert-True ($val.Combined -match 'sys\.dic') 'Validator should report invalid sys.dic size'
    Assert-True ($val.Combined -match 'matrix\.bin') 'Validator should report invalid matrix.bin size'
    Assert-True ($val.Combined -match 'Meanings\.md') 'Validator should report missing Meanings.md notice'
    Assert-True ($val.Combined -match 'kernel-cache') 'Validator should report kernel-cache directory'
    Assert-True ($val.Combined -match 'Bookmarks\.txt') 'Validator should report forbidden Bookmarks.txt'
    Assert-True ($val.Combined -match 'whisper-cli\.exe') 'Validator should report stray executable'
}

# Test 7: Optional GPU packaging (-GpuRuntime) passes -AllowGpu and fails default CPU validation
Run-Test 'Optional GPU packaging (-GpuRuntime) preserves GPU support with CPU-first guard' {
    if (-not (Test-Path -LiteralPath $GpuRuntime -PathType Container)) {
        Write-Host '  (skipped: GpuRuntime not present)'
        return
    }
    $gpuOut = Join-Path $runRootFull 'KotoBar Optional GPU\KotoBar-Windows-x64-gpu'
    $r = Invoke-PsFile -ScriptPath $PackageScript -ArgsList @(
        '-PreparedApp', $DemoBundle,
        '-GpuRuntime', $GpuRuntime,
        '-UseLocalBuild',
        '-Destination', $gpuOut
    )
    Assert-True ($r.ExitCode -eq 0) "GPU packaging failed: $($r.Combined)"
    Assert-True (Test-Path -LiteralPath (Join-Path $gpuOut 'app\ggml-cuda.dll') -PathType Leaf) 'Missing app\ggml-cuda.dll in GPU package'
    $readme = Get-Content -LiteralPath (Join-Path $gpuOut 'READ ME FIRST.txt') -Raw
    Assert-True ($readme -match 'optional NVIDIA GPU') 'GPU READ ME FIRST.txt should mention optional NVIDIA GPU'
    Assert-True ($readme -notmatch 'falls back to CPU') 'GPU READ ME FIRST.txt must not claim automatic CPU fallback'
    Assert-True ($readme -notmatch 'Unblock') 'READ ME FIRST.txt must not advise unblocking the ZIP'

    $cpuVal = Invoke-PsFile -ScriptPath $ValidateScript -ArgsList @('-Path', $gpuOut)
    Assert-True ($cpuVal.ExitCode -ne 0) 'Default CPU validator must reject GPU package'

    $gpuVal = Invoke-PsFile -ScriptPath $ValidateScript -ArgsList @('-Path', $gpuOut, '-AllowGpu')
    Assert-True ($gpuVal.ExitCode -eq 0) "GPU validator (-AllowGpu) failed: $($gpuVal.Combined)"
}

# Test 8: build.cmd CLI behavior, user data isolation, doc/launcher safety, and original demo bundle immutability
Run-Test 'build.cmd CLI flags, user data preservation, no Unblock advice, and original demo bundle untouched' {
    $help = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $BuildCmd + '" --help"')
    Assert-True ($help.ExitCode -eq 0) "build.cmd --help failed: $($help.Combined)"
    Assert-True ($help.StdOut -match '--app-only' -and $help.StdOut -match '--translator-only') "Unexpected build.cmd --help output: $($help.StdOut)"

    $bad = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $BuildCmd + '" --invalid-flag"')
    Assert-True ($bad.ExitCode -ne 0) 'build.cmd should reject unknown flags'

    # Verify generated launcher and READ ME FIRST.txt do not advise Unblock
    $launcher = Join-Path $localOut 'Start KotoBar.cmd'
    $launcherText = Get-Content -LiteralPath $launcher -Raw
    $readmeText = Get-Content -LiteralPath (Join-Path $localOut 'READ ME FIRST.txt') -Raw
    Assert-True ($launcherText -notmatch 'Unblock') 'Start KotoBar.cmd must not advise unblocking the ZIP'
    Assert-True ($readmeText -notmatch 'Unblock') 'READ ME FIRST.txt must not advise unblocking the ZIP'

    # Verify test harness isolated run root is a distinct child under WorkRoot
    Assert-True ($runRootFull -ine $workRootFull) 'Run directory must not equal WorkRoot'
    Assert-True ((Split-Path -Parent $runRootFull).TrimEnd('\') -ieq $workRootFull.TrimEnd('\')) 'Run directory must be a direct child of WorkRoot'

    # Verify packaging/launcher never modifies %LOCALAPPDATA%\Kiku user data
    $fakeLocalAppData = Join-Path $runRootFull 'FakeLocalAppData'
    $userDataDir = Join-Path $fakeLocalAppData 'KotoBar\Transcripts'
    [System.IO.Directory]::CreateDirectory($userDataDir) | Out-Null
    $userMarker = Join-Path $userDataDir 'sample.txt'
    [System.IO.File]::WriteAllText($userMarker, 'keep-my-notes')
    $chk = Invoke-Process -FileName 'cmd.exe' -Arguments ('/d /c ""' + $launcher + '" --check"') -EnvOverrides @{
        KOTOBAR_NO_PAUSE = '1'
        LOCALAPPDATA  = $fakeLocalAppData
    }
    Assert-True ($chk.ExitCode -eq 0) "Launcher --check failed with custom LOCALAPPDATA: $($chk.Combined)"
    Assert-True ((Get-Content -LiteralPath $userMarker -Raw) -eq 'keep-my-notes') 'User data in %LOCALAPPDATA%\Kiku was modified!'

    $demoSnapshotAfter = (Get-ChildItem -LiteralPath $DemoBundle -File -Recurse | Sort-Object FullName |
        ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }) -join "`n"
    Assert-True ($demoSnapshotBefore -eq $demoSnapshotAfter) 'Original demo bundle was modified!'
}

if (-not $KeepArtifacts -and $failed -eq 0) {
    $runItem = Get-Item -LiteralPath $runRootFull -ErrorAction SilentlyContinue
    $isSafeChild = (
        $null -ne $runItem -and
        $runItem.PSIsContainer -and
        -not ($runItem.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -and
        ((Split-Path -Parent $runItem.FullName).TrimEnd('\') -ieq $workRootFull.TrimEnd('\')) -and
        ($runItem.Name -eq $runId) -and
        (Test-Path -LiteralPath $runSentinel -PathType Leaf) -and
        ((Get-Content -LiteralPath $runSentinel -Raw) -eq $sentinelToken)
    )
    if ($isSafeChild) {
        Remove-Item -LiteralPath $runItem.FullName -Recurse -Force -ErrorAction SilentlyContinue
    } else {
        Write-Warning "Skipping cleanup: verified self-created child check failed for $runRootFull"
    }
}

Write-Host ''
Write-Host "Summary: $passed passed, $failed failed."
if ($failed -gt 0) { exit 1 }
exit 0
