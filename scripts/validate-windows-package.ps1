<#
.SYNOPSIS
Validates a packaged KotoBar Windows x64 portable folder before distribution or launch.

.DESCRIPTION
Checks required runtime assets, UniDic-lite 1.0.8 dictionary integrity, notices,
x64 PE headers, CPU-first vs optional GPU DLL imports, bundle hygiene (no user data,
caches, or stray executables), and Start KotoBar.cmd preflight execution.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true, Position = 0)]
    [string]$Path,

    [switch]$AllowGpu,

    [switch]$SkipLauncherCheck
)

$ErrorActionPreference = 'Stop'

$ExpectedSysDicBytes = 187680870L
$ExpectedMatrixBinBytes = 71544726L

$RequiredAppFiles = @(
    'kotobar.exe',
    'sys.dic',
    'matrix.bin',
    'ggml-small-q5_1.bin',
    'silero.bin',
    'whisper.dll',
    'ggml.dll',
    'ggml-base.dll',
    'ggml-cpu.dll',
    'AUTHORS',
    'BSD',
    'COPYING'
)

$RequiredTranslatorFiles = @(
    'kotobar_pool.exe',
    'onnxruntime-1.20.1.dll',
    'LICENSE'
)

$RequiredModelFiles = @(
    'config.json',
    'encoder_model_quantized.onnx',
    'head.bin',
    'LICENSE',
    'source.spm',
    'start.onnx',
    'step.onnx',
    'vocab.json'
)

$RequiredLicenseFiles = @(
    'COMPONENTS.md',
    'Meanings.md',
    'Silero-LICENSE',
    'Whisper-LICENSE'
)

$RequiredCrtDlls = @(
    'vcruntime140.dll',
    'vcruntime140_1.dll',
    'msvcp140.dll',
    'vcomp140.dll'
)

$SystemDlls = @(
    'kernel32.dll',
    'user32.dll',
    'gdi32.dll',
    'advapi32.dll',
    'shell32.dll',
    'ole32.dll',
    'oleaut32.dll',
    'winmm.dll',
    'comdlg32.dll',
    'gdiplus.dll',
    'ntdll.dll',
    'bcryptprimitives.dll',
    'bcrypt.dll',
    'ws2_32.dll',
    'crypt32.dll',
    'ucrtbase.dll',
    'msvcrt.dll',
    'shlwapi.dll',
    'version.dll',
    'rpcrt4.dll',
    'sechost.dll',
    'imm32.dll',
    'uxtheme.dll',
    'dwmapi.dll',
    'nvcuda.dll'
)

function Get-PeInfo {
    param([Parameter(Mandatory = $true)][string]$FilePath)

    $stream = [System.IO.File]::Open($FilePath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
    try {
        $reader = New-Object System.IO.BinaryReader($stream)
        if ($stream.Length -lt 64) {
            return @{ Valid = $false; Error = 'File is too small to be a Windows PE binary.' }
        }
        $stream.Position = 0
        if ($reader.ReadUInt16() -ne 0x5A4D) {
            return @{ Valid = $false; Error = 'Missing MZ header.' }
        }
        $stream.Position = 0x3C
        $peOffset = [int64]$reader.ReadUInt32()
        if ($peOffset -lt 0 -or ($peOffset + 24) -gt $stream.Length) {
            return @{ Valid = $false; Error = 'Invalid PE header offset.' }
        }
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x00004550) {
            return @{ Valid = $false; Error = 'Missing PE signature.' }
        }
        $machine = $reader.ReadUInt16()
        $numSections = $reader.ReadUInt16()
        $stream.Position = $peOffset + 20
        $optSize = $reader.ReadUInt16()
        $stream.Position = $peOffset + 24
        $optMagic = $reader.ReadUInt16()

        $ddOffset = if ($optMagic -eq 0x020B) { $peOffset + 24 + 112 } elseif ($optMagic -eq 0x010B) { $peOffset + 24 + 96 } else { -1 }
        $imports = New-Object System.Collections.Generic.List[string]

        if ($ddOffset -gt 0 -and ($ddOffset + 16) -le $stream.Length) {
            $stream.Position = $ddOffset + 8
            $impRva = $reader.ReadUInt32()
            $impSize = $reader.ReadUInt32()

            if ($impRva -ne 0 -and $impSize -gt 0) {
                $sections = New-Object System.Collections.Generic.List[hashtable]
                $secStart = $peOffset + 24 + $optSize
                for ($i = 0; $i -lt $numSections; $i++) {
                    $off = $secStart + ($i * 40)
                    if (($off + 40) -gt $stream.Length) { break }
                    $stream.Position = $off + 8
                    $vSize = $reader.ReadUInt32()
                    $vAddr = $reader.ReadUInt32()
                    $rawSize = $reader.ReadUInt32()
                    $rawPtr = $reader.ReadUInt32()
                    $span = [Math]::Max($vSize, $rawSize)
                    $sections.Add(@{ VA = [int64]$vAddr; Span = [int64]$span; Raw = [int64]$rawPtr })
                }

                $rvaToOffset = {
                    param([int64]$rva)
                    foreach ($s in $sections) {
                        if ($rva -ge $s.VA -and $rva -lt ($s.VA + $s.Span)) {
                            return $s.Raw + ($rva - $s.VA)
                        }
                    }
                    return -1L
                }

                $descOff = & $rvaToOffset ([int64]$impRva)
                while ($descOff -ge 0 -and ($descOff + 20) -le $stream.Length) {
                    $stream.Position = $descOff
                    $origThunk = $reader.ReadUInt32()
                    $ts = $reader.ReadUInt32()
                    $fwd = $reader.ReadUInt32()
                    $nameRva = $reader.ReadUInt32()
                    $firstThunk = $reader.ReadUInt32()
                    if ($origThunk -eq 0 -and $ts -eq 0 -and $fwd -eq 0 -and $nameRva -eq 0 -and $firstThunk -eq 0) {
                        break
                    }
                    if ($nameRva -ne 0) {
                        $nameOff = & $rvaToOffset ([int64]$nameRva)
                        if ($nameOff -ge 0 -and $nameOff -lt $stream.Length) {
                            $stream.Position = $nameOff
                            $bytes = New-Object System.Collections.Generic.List[byte]
                            while ($stream.Position -lt $stream.Length -and $bytes.Count -lt 260) {
                                $b = $reader.ReadByte()
                                if ($b -eq 0) { break }
                                $bytes.Add($b)
                            }
                            if ($bytes.Count -gt 0) {
                                $imports.Add([System.Text.Encoding]::ASCII.GetString($bytes.ToArray()))
                            }
                        }
                    }
                    $descOff += 20
                }
            }
        }

        return @{
            Valid   = $true
            IsX64   = ($machine -eq 0x8664 -and $optMagic -eq 0x020B)
            Machine = $machine
            Imports = $imports.ToArray()
        }
    } finally {
        $stream.Dispose()
    }
}

function Test-IsSystemDll {
    param([string]$Name)
    $lower = $Name.ToLowerInvariant()
    if ($SystemDlls -contains $lower) { return $true }
    if ($lower.StartsWith('api-ms-win-') -or $lower.StartsWith('ext-ms-win-')) { return $true }
    return $false
}

function Test-IsCudaDll {
    param([string]$Name)
    $lower = $Name.ToLowerInvariant()
    return (
        $lower -eq 'ggml-cuda.dll' -or
        $lower -eq 'nvcuda.dll' -or
        $lower -like 'cudart*.dll' -or
        $lower -like 'cublas*.dll' -or
        $lower -like 'nvrtc*.dll' -or
        $lower -like 'nvblas*.dll'
    )
}

$errors = New-Object System.Collections.Generic.List[string]
$addError = {
    param([string]$Message)
    $errors.Add($Message)
}

if (-not (Test-Path -LiteralPath $Path -PathType Container)) {
    Write-Error "Package directory not found: $Path. Extract the KotoBar ZIP or run scripts/package-windows.ps1 first."
    exit 1
}

$root = (Get-Item -LiteralPath $Path).FullName

function Test-RequiredFile {
    param(
        [string]$RelativePath,
        [long]$ExactBytes = -1
    )
    $full = Join-Path $root $RelativePath
    if (-not (Test-Path -LiteralPath $full -PathType Leaf)) {
        & $addError "Missing required file: $RelativePath"
        return $null
    }
    $item = Get-Item -LiteralPath $full
    if ($item.Length -le 0) {
        & $addError "Required file is empty (0 bytes): $RelativePath"
        return $item
    }
    if ($ExactBytes -ge 0 -and $item.Length -ne $ExactBytes) {
        & $addError "Unexpected file size for ${RelativePath}: got $($item.Length) bytes, expected $ExactBytes bytes (UniDic-lite 1.0.8)."
    }
    return $item
}

# 1. Required root files
Test-RequiredFile 'Start KotoBar.cmd' | Out-Null
Test-RequiredFile 'READ ME FIRST.txt' | Out-Null

# 2. Required app files
foreach ($name in $RequiredAppFiles) {
    $expected = if ($name -eq 'sys.dic') { $ExpectedSysDicBytes } elseif ($name -eq 'matrix.bin') { $ExpectedMatrixBinBytes } else { -1L }
    Test-RequiredFile ("app\$name") -ExactBytes $expected | Out-Null
}
foreach ($dll in $RequiredCrtDlls) {
    Test-RequiredFile ("app\$dll") | Out-Null
}

# 3. Required translator and model files
foreach ($name in $RequiredTranslatorFiles) {
    Test-RequiredFile ("translator\$name") | Out-Null
}
foreach ($dll in $RequiredCrtDlls) {
    Test-RequiredFile ("translator\$dll") | Out-Null
}
foreach ($name in $RequiredModelFiles) {
    Test-RequiredFile ("translator\model\$name") | Out-Null
}

# 4. Required notices
foreach ($name in $RequiredLicenseFiles) {
    Test-RequiredFile ("licenses\$name") | Out-Null
}

# 5. PE architecture and CPU vs optional GPU DLL import checks
$detectedGpu = $false
$peTargets = @(
    'app\kotobar.exe',
    'app\whisper.dll',
    'app\ggml.dll',
    'app\ggml-base.dll',
    'app\ggml-cpu.dll',
    'translator\kotobar_pool.exe',
    'translator\onnxruntime-1.20.1.dll'
)

$appDir = Join-Path $root 'app'
$cudaDllFilesInApp = @()
if (Test-Path -LiteralPath $appDir -PathType Container) {
    $cudaDllFilesInApp = @(Get-ChildItem -LiteralPath $appDir -File -Filter '*.dll' | Where-Object { Test-IsCudaDll $_.Name })
    if (Test-Path -LiteralPath (Join-Path $appDir 'ggml-cuda.dll') -PathType Leaf) {
        $peTargets += 'app\ggml-cuda.dll'
    }
}

foreach ($rel in $peTargets) {
    $full = Join-Path $root $rel
    if (-not (Test-Path -LiteralPath $full -PathType Leaf)) { continue }
    $info = Get-PeInfo -FilePath $full
    if (-not $info.Valid) {
        & $addError "Invalid Windows executable/DLL ($rel): $($info.Error)"
        continue
    }
    if (-not $info.IsX64) {
        & $addError "Binary is not Windows x64 (AMD64): $rel"
        continue
    }

    $binDir = Split-Path -Parent $full
    foreach ($imp in $info.Imports) {
        if (Test-IsCudaDll $imp) {
            if ($imp.ToLowerInvariant() -ne 'nvcuda.dll') {
                $detectedGpu = $true
            }
            if (-not $AllowGpu) {
                & $addError "CPU package violation: $rel imports CUDA library '$imp'. Use CPU whisper.cpp v1.8.7 DLLs (-CpuRuntime) or validate with -AllowGpu."
                continue
            }
        }
        if (-not (Test-IsSystemDll $imp)) {
            $depPath = Join-Path $binDir $imp
            if (-not (Test-Path -LiteralPath $depPath -PathType Leaf)) {
                & $addError "Missing local DLL dependency: $rel imports '$imp' which is not present in $(Split-Path -Parent $rel)."
            }
        }
    }
}

if (-not $AllowGpu -and $cudaDllFilesInApp.Count -gt 0) {
    $names = ($cudaDllFilesInApp | Select-Object -ExpandProperty Name) -join ', '
    & $addError "CPU package contains unexpected CUDA DLL(s) in app\: $names. Remove them or validate with -AllowGpu."
}

if (Test-Path -LiteralPath (Join-Path $root 'app\parakeet')) {
    foreach ($name in @('app\parakeet\model.int8.onnx', 'app\parakeet\model.int8.weights', 'app\parakeet\tokens.txt', 'licenses\Parakeet-NOTICE')) {
        Test-RequiredFile $name | Out-Null
    }
}

# 6. Bundle hygiene: disallow stray executables, caches, debug symbols, or user data
$allFiles = @(Get-ChildItem -LiteralPath $root -File -Recurse)
$allDirs = @(Get-ChildItem -LiteralPath $root -Directory -Recurse)
$allowedExes = @('app\kotobar.exe', 'translator\kotobar_pool.exe')

foreach ($d in $allDirs) {
    $relDir = $d.FullName.Substring($root.Length).TrimStart('\')
    $lowerDir = $relDir.ToLowerInvariant()
    if ($lowerDir -like '*kernel-cache*' -or $lowerDir -like '*backup*' -or $lowerDir -like '*preview*') {
        & $addError "Unexpected cache or temporary directory in package: $relDir"
    }
}

foreach ($f in $allFiles) {
    $relFile = $f.FullName.Substring($root.Length).TrimStart('\')
    $lower = $relFile.ToLowerInvariant()
    if ($lower.EndsWith('.exe') -and ($allowedExes -notcontains $lower)) {
        & $addError "Unexpected executable in package: $relFile (only app\kotobar.exe and translator\kotobar_pool.exe are allowed)."
    }
    if (
        $lower -like '*kernel-cache*' -or
        $lower -like '*backup*' -or
        $lower -like '*preview*' -or
        $lower -like '*bookmarks.txt' -or
        $lower -like '*reading-v1*' -or
        $lower -like '*.lock' -or
        $lower -like '*.pdb' -or
        $lower -like '*.kotobar' -or
        $lower -eq 'translator\kotobar.json'
    ) {
        & $addError "Forbidden user data, cache, or debug file in package: $relFile"
    }
}

# 7. Launcher preflight check
$launcher = Join-Path $root 'Start KotoBar.cmd'
if (-not $SkipLauncherCheck -and (Test-Path -LiteralPath $launcher -PathType Leaf)) {
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = 'cmd.exe'
    $psi.Arguments = '/d /c ""' + $launcher + '" --check"'
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.CreateNoWindow = $true
    $psi.EnvironmentVariables['KOTOBAR_NO_PAUSE'] = '1'
    $proc = [System.Diagnostics.Process]::Start($psi)
    $stdout = $proc.StandardOutput.ReadToEnd()
    $stderr = $proc.StandardError.ReadToEnd()
    $proc.WaitForExit()
    if ($proc.ExitCode -ne 0) {
        $detail = ($stdout + "`n" + $stderr).Trim()
        & $addError "Start KotoBar.cmd --check failed (exit $($proc.ExitCode)): $detail"
    }
}

if ($errors.Count -gt 0) {
    Write-Host "KotoBar Windows package validation FAILED ($($errors.Count) issue(s)) for: $root"
    foreach ($err in $errors) {
        Write-Host "  - $err"
    }
    exit 1
}

$mode = if ($detectedGpu) { 'GPU (optional NVIDIA CUDA)' } else { 'CPU-only' }
Write-Host "OK: Valid KotoBar Windows x64 package ($mode, $($allFiles.Count) files): $root"
exit 0
