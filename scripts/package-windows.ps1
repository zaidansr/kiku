<#
.SYNOPSIS
Packages KotoBar for Windows x64 as an offline, portable, non-admin folder (CPU-first by default, with optional GPU runtime).

.DESCRIPTION
Preserves the existing positional/named CLI:
  scripts/package-windows.ps1 -PreparedApp <dir> -CpuRuntime <dir> -VisualCppRedist <dir> -Destination <dir>

Also supports easy local packaging of the current repo build:
  scripts/package-windows.ps1 -PreparedApp <runtime-bundle> -UseLocalBuild -Destination <dir> [-ZipPath <zip>]

Validates all inputs before touching Destination, supports paths with spaces and
special characters, generates a preflight-checking Start KotoBar.cmd launcher,
preserves third-party notices, never touches user data in %LOCALAPPDATA%\Kiku,
and validates the finished package with scripts/validate-windows-package.ps1.
#>
[CmdletBinding()]
param(
    [Parameter(Position = 0)]
    [string]$PreparedApp,

    [Parameter(Position = 1)]
    [string]$CpuRuntime,

    [Parameter(Position = 2)]
    [string]$VisualCppRedist,

    [Parameter(Mandatory = $true, Position = 3)]
    [string]$Destination,

    [string]$AppExe,

    [string]$TranslatorExe,

    [string]$GpuRuntime,

    [switch]$UseLocalBuild,

    [string]$ZipPath
)

$ErrorActionPreference = 'Stop'

$RepoRoot = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$ValidatorScript = Join-Path $PSScriptRoot 'validate-windows-package.ps1'

$ExpectedSysDicBytes = 187680870L
$ExpectedMatrixBinBytes = 71544726L

$VcRedistDlls = @(
    'concrt140.dll',
    'msvcp140.dll',
    'msvcp140_1.dll',
    'msvcp140_2.dll',
    'msvcp140_atomic_wait.dll',
    'msvcp140_codecvt_ids.dll',
    'vccorlib140.dll',
    'vcruntime140.dll',
    'vcruntime140_1.dll',
    'vcruntime140_threads.dll',
    'vcomp140.dll'
)

$ModelFiles = @(
    'config.json',
    'encoder_model_quantized.onnx',
    'head.bin',
    'LICENSE',
    'source.spm',
    'start.onnx',
    'step.onnx',
    'vocab.json'
)

function Resolve-CallerPath {
    param([Parameter(Mandatory = $true)][string]$Path)
    if ([string]::IsNullOrWhiteSpace($Path)) {
        throw 'Path cannot be empty.'
    }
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

function Test-PathEqualOrInside {
    param(
        [Parameter(Mandatory = $true)][string]$Candidate,
        [Parameter(Mandatory = $true)][string]$Base
    )
    $c = $Candidate.TrimEnd('\')
    $b = $Base.TrimEnd('\')
    return ($c -ieq $b) -or $c.StartsWith($b + '\', [System.StringComparison]::OrdinalIgnoreCase)
}

function Test-ExistingAncestorIsFile {
    param([Parameter(Mandatory = $true)][string]$FullPath)
    $cur = Split-Path -Parent $FullPath
    while (-not [string]::IsNullOrWhiteSpace($cur)) {
        if (Test-Path -LiteralPath $cur) {
            if (Test-Path -LiteralPath $cur -PathType Leaf) {
                return $cur
            }
            return $null
        }
        $parent = Split-Path -Parent $cur
        if ($parent -eq $cur) { break }
        $cur = $parent
    }
    return $null
}

function Get-PeImports {
    param([Parameter(Mandatory = $true)][string]$FilePath)

    $stream = [System.IO.File]::Open($FilePath, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::Read)
    try {
        $reader = New-Object System.IO.BinaryReader($stream)
        if ($stream.Length -lt 64 -or $reader.ReadUInt16() -ne 0x5A4D) { return @() }
        $stream.Position = 0x3C
        $peOffset = [int64]$reader.ReadUInt32()
        if ($peOffset -lt 0 -or ($peOffset + 26) -gt $stream.Length) { return @() }
        $stream.Position = $peOffset
        if ($reader.ReadUInt32() -ne 0x00004550) { return @() }
        $null = $reader.ReadUInt16() # machine
        $numSections = $reader.ReadUInt16()
        $stream.Position = $peOffset + 20
        $optSize = $reader.ReadUInt16()
        $stream.Position = $peOffset + 24
        $optMagic = $reader.ReadUInt16()
        $ddOffset = if ($optMagic -eq 0x020B) { $peOffset + 24 + 112 } elseif ($optMagic -eq 0x010B) { $peOffset + 24 + 96 } else { -1 }
        if ($ddOffset -lt 0 -or ($ddOffset + 16) -gt $stream.Length) { return @() }

        $stream.Position = $ddOffset + 8
        $impRva = $reader.ReadUInt32()
        $impSize = $reader.ReadUInt32()
        if ($impRva -eq 0 -or $impSize -eq 0) { return @() }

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
            $sections.Add(@{ VA = [int64]$vAddr; Span = [int64][Math]::Max($vSize, $rawSize); Raw = [int64]$rawPtr })
        }

        $rvaToOffset = {
            param([int64]$rva)
            foreach ($s in $sections) {
                if ($rva -ge $s.VA -and $rva -lt ($s.VA + $s.Span)) { return $s.Raw + ($rva - $s.VA) }
            }
            return -1L
        }

        $imports = New-Object System.Collections.Generic.List[string]
        $descOff = & $rvaToOffset ([int64]$impRva)
        while ($descOff -ge 0 -and ($descOff + 20) -le $stream.Length) {
            $stream.Position = $descOff
            $orig = $reader.ReadUInt32()
            $ts = $reader.ReadUInt32()
            $fwd = $reader.ReadUInt32()
            $nameRva = $reader.ReadUInt32()
            $ft = $reader.ReadUInt32()
            if ($orig -eq 0 -and $ts -eq 0 -and $fwd -eq 0 -and $nameRva -eq 0 -and $ft -eq 0) { break }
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
                    if ($bytes.Count -gt 0) { $imports.Add([System.Text.Encoding]::ASCII.GetString($bytes.ToArray())) }
                }
            }
            $descOff += 20
        }
        return $imports.ToArray()
    } finally {
        $stream.Dispose()
    }
}

function Test-HasCudaImport {
    param([string]$DllPath)
    foreach ($imp in (Get-PeImports -FilePath $DllPath)) {
        $lower = $imp.ToLowerInvariant()
        if ($lower -eq 'ggml-cuda.dll' -or $lower -eq 'nvcuda.dll' -or $lower -like 'cudart*.dll' -or $lower -like 'cublas*.dll') {
            return $true
        }
    }
    return $false
}

function Resolve-FirstExistingFile {
    param([string[]]$Candidates)
    foreach ($c in $Candidates) {
        if (-not [string]::IsNullOrWhiteSpace($c) -and (Test-Path -LiteralPath $c -PathType Leaf)) {
            return (Get-Item -LiteralPath $c).FullName
        }
    }
    return $null
}

function Resolve-VisualCppRedistFiles {
    param([string]$RedistRoot, [string]$FallbackAppDir)

    $searchRoots = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($RedistRoot)) {
        $searchRoots.Add($RedistRoot)
    } else {
        foreach ($pf in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
            if ([string]::IsNullOrWhiteSpace($pf)) { continue }
            $vsRoot = Join-Path $pf 'Microsoft Visual Studio'
            if (-not (Test-Path -LiteralPath $vsRoot -PathType Container)) { continue }
            $msvcDirs = @(Get-ChildItem -LiteralPath $vsRoot -Directory -ErrorAction SilentlyContinue |
                ForEach-Object { Get-ChildItem -LiteralPath $_.FullName -Directory -ErrorAction SilentlyContinue } |
                ForEach-Object {
                    $m = Join-Path $_.FullName 'VC\Redist\MSVC'
                    if (Test-Path -LiteralPath $m -PathType Container) {
                        Get-ChildItem -LiteralPath $m -Directory -ErrorAction SilentlyContinue |
                            Where-Object { $_.Name -match '^\d+\.' }
                    }
                } |
                Sort-Object Name -Descending)
            foreach ($d in $msvcDirs) {
                $x64 = Join-Path $d.FullName 'x64'
                if (Test-Path -LiteralPath $x64 -PathType Container) { $searchRoots.Add($x64) }
            }
        }
        if (-not [string]::IsNullOrWhiteSpace($FallbackAppDir) -and (Test-Path -LiteralPath $FallbackAppDir -PathType Container)) {
            $searchRoots.Add($FallbackAppDir)
        }
    }

    foreach ($candidate in $searchRoots) {
        if (-not (Test-Path -LiteralPath $candidate -PathType Container)) { continue }

        # Layout 1: ...\x64 containing Microsoft.VC143.CRT & Microsoft.VC143.OpenMP (or ...\MSVC\<ver> containing x64\)
        $x64Base = $candidate
        if (-not (Test-Path -LiteralPath (Join-Path $x64Base 'Microsoft.VC143.CRT') -PathType Container)) {
            $nestedX64 = Join-Path $candidate 'x64'
            if (Test-Path -LiteralPath (Join-Path $nestedX64 'Microsoft.VC143.CRT') -PathType Container) {
                $x64Base = $nestedX64
            }
        }

        $crtDir = Join-Path $x64Base 'Microsoft.VC143.CRT'
        $ompDir = Join-Path $x64Base 'Microsoft.VC143.OpenMP'
        if ((Test-Path -LiteralPath $crtDir -PathType Container) -and (Test-Path -LiteralPath $ompDir -PathType Container)) {
            $files = @(Get-ChildItem -LiteralPath $crtDir -File -Filter '*.dll') +
                     @(Get-ChildItem -LiteralPath $ompDir -File -Filter '*.dll')
            if ($files.Count -gt 0) {
                return @{ Source = $x64Base; Files = ($files | Select-Object -ExpandProperty FullName) }
            }
        }

        # Layout 2: flat folder containing the VC143 CRT + OpenMP DLLs (e.g. an existing prepared app folder)
        $flatFiles = New-Object System.Collections.Generic.List[string]
        $allPresent = $true
        foreach ($dll in $VcRedistDlls) {
            $p = Join-Path $candidate $dll
            if (Test-Path -LiteralPath $p -PathType Leaf) {
                $flatFiles.Add((Get-Item -LiteralPath $p).FullName)
            } else {
                $allPresent = $false
                break
            }
        }
        if ($allPresent) {
            return @{ Source = $candidate; Files = $flatFiles.ToArray() }
        }
    }

    return $null
}

# --- Preflight: validate all inputs BEFORE touching Destination ---

$preflightErrors = New-Object System.Collections.Generic.List[string]

if (-not [string]::IsNullOrWhiteSpace($CpuRuntime) -and -not [string]::IsNullOrWhiteSpace($GpuRuntime)) {
    throw 'Specify either -CpuRuntime (CPU-first default) or -GpuRuntime (optional NVIDIA CUDA), not both.'
}

$isGpu = -not [string]::IsNullOrWhiteSpace($GpuRuntime)

if ([string]::IsNullOrWhiteSpace($PreparedApp)) {
    if (Test-Path -LiteralPath (Join-Path $RepoRoot 'app\sys.dic') -PathType Leaf) {
        $PreparedApp = $RepoRoot
    } else {
        throw "No -PreparedApp folder was provided and '$RepoRoot\app\sys.dic' does not exist. Pass -PreparedApp pointing to a prepared KotoBar app folder or an unpacked KotoBar-Windows-x64-beta bundle."
    }
} else {
    $PreparedApp = Resolve-CallerPath $PreparedApp
}

if (-not [string]::IsNullOrWhiteSpace($CpuRuntime)) { $CpuRuntime = Resolve-CallerPath $CpuRuntime }
if (-not [string]::IsNullOrWhiteSpace($GpuRuntime)) { $GpuRuntime = Resolve-CallerPath $GpuRuntime }
if (-not [string]::IsNullOrWhiteSpace($VisualCppRedist)) { $VisualCppRedist = Resolve-CallerPath $VisualCppRedist }
if (-not [string]::IsNullOrWhiteSpace($AppExe)) { $AppExe = Resolve-CallerPath $AppExe }
if (-not [string]::IsNullOrWhiteSpace($TranslatorExe)) { $TranslatorExe = Resolve-CallerPath $TranslatorExe }

if (-not (Test-Path -LiteralPath $PreparedApp -PathType Container)) {
    throw "PreparedApp folder not found: $PreparedApp"
}
$PreparedAppFull = (Get-Item -LiteralPath $PreparedApp).FullName

$destFull = Resolve-CallerPath $Destination
$destTrim = $destFull.TrimEnd('\')
$rootTrim = ([System.IO.Path]::GetPathRoot($destFull)).TrimEnd('\')

if ($destTrim -ieq $rootTrim) {
    throw "Refusing to package into filesystem root '$destFull'. Choose a dedicated new output folder."
}
if (Test-PathEqualOrInside -Candidate $RepoRoot -Base $destFull) {
    throw "Refusing to package into repository or ancestor path '$destFull'. Choose a dedicated new output folder."
}
if ((Test-PathEqualOrInside -Candidate $destFull -Base $PreparedAppFull) -or (Test-PathEqualOrInside -Candidate $PreparedAppFull -Base $destFull)) {
    throw "Destination '$destFull' cannot overlap with PreparedApp '$PreparedAppFull'."
}
foreach ($srcDir in @($CpuRuntime, $GpuRuntime, $VisualCppRedist)) {
    if (-not [string]::IsNullOrWhiteSpace($srcDir)) {
        if ((Test-PathEqualOrInside -Candidate $destFull -Base $srcDir) -or (Test-PathEqualOrInside -Candidate $srcDir -Base $destFull)) {
            throw "Destination '$destFull' cannot overlap with input directory '$srcDir'."
        }
    }
}
if (Test-Path -LiteralPath $destFull) {
    throw "Choose a new, empty output path (already exists: $destFull)."
}
$blockingDestAncestor = Test-ExistingAncestorIsFile -FullPath $destFull
if ($blockingDestAncestor) {
    throw "Destination parent path is an existing file: $blockingDestAncestor"
}

$zipFull = $null
$zipDir = $null
$sumPath = $null
if (-not [string]::IsNullOrWhiteSpace($ZipPath)) {
    $zipFull = Resolve-CallerPath $ZipPath
    $zipDir = Split-Path -Parent $zipFull
    if ([string]::IsNullOrWhiteSpace($zipDir)) {
        throw "Invalid ZipPath '$ZipPath': missing parent directory."
    }
    $sumPath = Join-Path $zipDir 'SHA256SUMS.txt'

    if ((Test-PathEqualOrInside -Candidate $zipFull -Base $destFull) -or (Test-PathEqualOrInside -Candidate $destFull -Base $zipFull)) {
        throw "ZipPath '$zipFull' cannot overlap with Destination '$destFull'."
    }
    if ((Test-PathEqualOrInside -Candidate $sumPath -Base $destFull) -or (Test-PathEqualOrInside -Candidate $destFull -Base $sumPath)) {
        throw "Checksum path '$sumPath' cannot overlap with Destination '$destFull'."
    }
    if ($zipFull.TrimEnd('\') -ieq $sumPath.TrimEnd('\')) {
        throw "ZipPath '$zipFull' cannot collide with SHA256SUMS.txt."
    }
    if (Test-Path -LiteralPath $zipFull) {
        throw "ZipPath already exists: $zipFull. Choose a new ZIP output path."
    }
    if (Test-Path -LiteralPath $sumPath) {
        throw "Checksum file already exists: $sumPath. Choose a fresh output directory for -ZipPath so existing SHA256SUMS.txt is not overwritten."
    }
    $blockingZipAncestor = Test-ExistingAncestorIsFile -FullPath $zipFull
    if ($blockingZipAncestor) {
        throw "ZipPath parent path is an existing file: $blockingZipAncestor"
    }
}

# Resolve app and translator executables
$resolvedAppExe = $null
if (-not [string]::IsNullOrWhiteSpace($AppExe)) {
    $resolvedAppExe = Resolve-FirstExistingFile @($AppExe)
    if (-not $resolvedAppExe) { $preflightErrors.Add("AppExe not found: $AppExe") }
} elseif ($UseLocalBuild) {
    $resolvedAppExe = Resolve-FirstExistingFile @(
        (Join-Path $RepoRoot 'target\release\kotobar.exe'),
        (Join-Path $RepoRoot 'app\kotobar.exe')
    )
    if (-not $resolvedAppExe) {
        $preflightErrors.Add("Local app binary not found in '$RepoRoot\target\release\kotobar.exe' or '$RepoRoot\app\kotobar.exe'. Run build.cmd first.")
    }
} else {
    $resolvedAppExe = Resolve-FirstExistingFile @((Join-Path $PreparedAppFull 'app\kotobar.exe'))
    if (-not $resolvedAppExe) {
        $preflightErrors.Add("Missing app executable: $PreparedAppFull\app\kotobar.exe (pass -UseLocalBuild or -AppExe to supply a freshly built kotobar.exe).")
    }
}

$resolvedTranslatorExe = $null
if (-not [string]::IsNullOrWhiteSpace($TranslatorExe)) {
    $resolvedTranslatorExe = Resolve-FirstExistingFile @($TranslatorExe)
    if (-not $resolvedTranslatorExe) { $preflightErrors.Add("TranslatorExe not found: $TranslatorExe") }
} elseif ($UseLocalBuild) {
    $resolvedTranslatorExe = Resolve-FirstExistingFile @(
        (Join-Path $RepoRoot 'translator\target\release\kotobar_translate.exe'),
        (Join-Path $RepoRoot 'translator\kotobar_pool.exe')
    )
    if (-not $resolvedTranslatorExe) {
        $preflightErrors.Add("Local translator binary not found in '$RepoRoot\translator\target\release\kotobar_translate.exe' or '$RepoRoot\translator\kotobar_pool.exe'. Run build.cmd first.")
    }
} else {
    $resolvedTranslatorExe = Resolve-FirstExistingFile @((Join-Path $PreparedAppFull 'translator\kotobar_pool.exe'))
    if (-not $resolvedTranslatorExe) {
        $preflightErrors.Add("Missing translator executable: $PreparedAppFull\translator\kotobar_pool.exe (pass -UseLocalBuild or -TranslatorExe to supply kotobar_translate.exe).")
    }
}

# Resolve core app assets and notices
$appAssetMap = @{}
foreach ($name in @('sys.dic', 'matrix.bin', 'ggml-small-q5_1.bin', 'silero.bin')) {
    $p = Resolve-FirstExistingFile @((Join-Path $PreparedAppFull "app\$name"))
    if (-not $p) {
        $preflightErrors.Add("Missing required app asset: $PreparedAppFull\app\$name")
    } else {
        $len = (Get-Item -LiteralPath $p).Length
        if ($name -eq 'sys.dic' -and $len -ne $ExpectedSysDicBytes) {
            $preflightErrors.Add("Invalid sys.dic size ($len bytes, expected $ExpectedSysDicBytes bytes for UniDic-lite 1.0.8): $p")
        } elseif ($name -eq 'matrix.bin' -and $len -ne $ExpectedMatrixBinBytes) {
            $preflightErrors.Add("Invalid matrix.bin size ($len bytes, expected $ExpectedMatrixBinBytes bytes for UniDic-lite 1.0.8): $p")
        } elseif ($len -le 0) {
            $preflightErrors.Add("Required app asset is empty: $p")
        }
        $appAssetMap[$name] = $p
    }
}

# Optional Parakeet speech model. Without it the app uses Whisper.
$parakeetMap = @{}
$parakeetSource = Join-Path $PreparedAppFull 'app\parakeet'
if (Test-Path -LiteralPath $parakeetSource -PathType Container) {
    foreach ($name in @('model.int8.onnx', 'model.int8.weights', 'tokens.txt')) {
        $p = Resolve-FirstExistingFile @((Join-Path $parakeetSource $name))
        if (-not $p -or (Get-Item -LiteralPath $p).Length -le 0) {
            $preflightErrors.Add("Missing or empty Parakeet file: $parakeetSource\$name")
        } else {
            $parakeetMap[$name] = $p
        }
    }
}

foreach ($notice in @('AUTHORS', 'BSD', 'COPYING')) {
    $p = Resolve-FirstExistingFile @(
        (Join-Path $PreparedAppFull "app\$notice"),
        (Join-Path $RepoRoot "Netflix\$notice")
    )
    if (-not $p) {
        $preflightErrors.Add("Missing dictionary notice '$notice' in '$PreparedAppFull\app' or '$RepoRoot\Netflix'.")
    } else {
        $appAssetMap[$notice] = $p
    }
}

# Resolve translator runtime, notice, and model files
$onnxPath = Resolve-FirstExistingFile @((Join-Path $PreparedAppFull 'translator\onnxruntime-1.20.1.dll'))
if (-not $onnxPath) {
    $preflightErrors.Add("Missing translator runtime: $PreparedAppFull\translator\onnxruntime-1.20.1.dll")
}
$translatorLicense = Resolve-FirstExistingFile @(
    (Join-Path $PreparedAppFull 'translator\LICENSE'),
    (Join-Path $RepoRoot 'translator\LICENSE')
)
if (-not $translatorLicense) {
    $preflightErrors.Add("Missing translator notice 'LICENSE' in '$PreparedAppFull\translator' or '$RepoRoot\translator'.")
}

$modelAssetMap = @{}
foreach ($name in $ModelFiles) {
    $p = Resolve-FirstExistingFile @((Join-Path $PreparedAppFull "translator\model\$name"))
    if (-not $p) {
        $preflightErrors.Add("Missing translator model file: $PreparedAppFull\translator\model\$name")
    } elseif ((Get-Item -LiteralPath $p).Length -le 0) {
        $preflightErrors.Add("Translator model file is empty: $p")
    } else {
        $modelAssetMap[$name] = $p
    }
}

# Resolve top-level licenses
$licenseMap = @{}
$noticeNames = @('Meanings.md', 'Silero-LICENSE', 'Whisper-LICENSE')
if ($parakeetMap.Count -gt 0) { $noticeNames += 'Parakeet-NOTICE' }
foreach ($name in $noticeNames) {
    $p = Resolve-FirstExistingFile @(
        (Join-Path $PreparedAppFull $name),
        (Join-Path $PreparedAppFull "licenses\$name"),
        (Join-Path $RepoRoot $name)
    )
    if (-not $p) {
        $preflightErrors.Add("Missing third-party notice '$name' in '$PreparedAppFull', '$PreparedAppFull\licenses', or '$RepoRoot'.")
    } else {
        $licenseMap[$name] = $p
    }
}
$componentsDoc = Resolve-FirstExistingFile @(
    (Join-Path $RepoRoot 'docs\COMPONENTS.md'),
    (Join-Path $PreparedAppFull 'licenses\COMPONENTS.md')
)
if (-not $componentsDoc) {
    $preflightErrors.Add("Missing components notice 'docs\COMPONENTS.md'.")
} else {
    $licenseMap['COMPONENTS.md'] = $componentsDoc
}

# Resolve speech runtime DLLs (CPU-first or optional GPU)
$speechDllPaths = New-Object System.Collections.Generic.List[string]
$coreSpeechDlls = @('whisper.dll', 'ggml.dll', 'ggml-base.dll', 'ggml-cpu.dll')

if ($isGpu) {
    if (-not (Test-Path -LiteralPath $GpuRuntime -PathType Container)) {
        $preflightErrors.Add("GpuRuntime folder not found: $GpuRuntime")
    } else {
        $gpuFull = (Get-Item -LiteralPath $GpuRuntime).FullName
        foreach ($name in ($coreSpeechDlls + @('ggml-cuda.dll'))) {
            $p = Resolve-FirstExistingFile @((Join-Path $gpuFull $name))
            if (-not $p) {
                $preflightErrors.Add("Missing GPU speech DLL in GpuRuntime: $gpuFull\$name")
            } else {
                $speechDllPaths.Add($p)
            }
        }
        $cudaSupport = @(Get-ChildItem -LiteralPath $gpuFull -File -Filter '*.dll' | Where-Object {
            $n = $_.Name.ToLowerInvariant()
            $n -like 'cudart*.dll' -or $n -like 'cublas*.dll' -or $n -like 'nvrtc*.dll' -or $n -like 'nvblas*.dll'
        })
        foreach ($f in $cudaSupport) {
            $speechDllPaths.Add($f.FullName)
        }
        $ggmlCudaPath = Join-Path $gpuFull 'ggml-cuda.dll'
        if (Test-Path -LiteralPath $ggmlCudaPath -PathType Leaf) {
            foreach ($imp in (Get-PeImports -FilePath $ggmlCudaPath)) {
                $lower = $imp.ToLowerInvariant()
                if (($lower -like 'cudart*.dll' -or $lower -like 'cublas*.dll') -and -not (Test-Path -LiteralPath (Join-Path $gpuFull $imp) -PathType Leaf)) {
                    $preflightErrors.Add("GpuRuntime is missing CUDA DLL '$imp' imported by ggml-cuda.dll.")
                }
            }
        }
    }
} else {
    $cpuSource = $CpuRuntime
    if ([string]::IsNullOrWhiteSpace($cpuSource)) {
        $candidateApp = Join-Path $PreparedAppFull 'app'
        $candidateGgml = Join-Path $candidateApp 'ggml.dll'
        if ((Test-Path -LiteralPath $candidateGgml -PathType Leaf) -and -not (Test-HasCudaImport $candidateGgml)) {
            $cpuSource = $candidateApp
        } else {
            $preflightErrors.Add("CpuRuntime not specified and '$candidateApp' does not contain CPU-only whisper.cpp v1.8.7 DLLs. Pass -CpuRuntime <path-to-whisper-cpu-Release>.")
        }
    }
    if (-not [string]::IsNullOrWhiteSpace($cpuSource)) {
        if (-not (Test-Path -LiteralPath $cpuSource -PathType Container)) {
            $preflightErrors.Add("CpuRuntime folder not found: $cpuSource")
        } else {
            $cpuFull = (Get-Item -LiteralPath $cpuSource).FullName
            foreach ($name in $coreSpeechDlls) {
                $p = Resolve-FirstExistingFile @((Join-Path $cpuFull $name))
                if (-not $p) {
                    $preflightErrors.Add("Missing CPU speech DLL in CpuRuntime: $cpuFull\$name")
                } else {
                    if ($name -in @('ggml.dll', 'whisper.dll') -and (Test-HasCudaImport $p)) {
                        $preflightErrors.Add("CpuRuntime contains a CUDA-dependent $name ($p). Use the CPU whisper-bin-x64.zip DLLs from whisper.cpp v1.8.7, or pass -GpuRuntime for an optional GPU package.")
                    }
                    $speechDllPaths.Add($p)
                }
            }
        }
    }
}

# Resolve Visual C++ CRT/OpenMP redistributables
$vcRedistInfo = Resolve-VisualCppRedistFiles -RedistRoot $VisualCppRedist -FallbackAppDir (Join-Path $PreparedAppFull 'app')
if (-not $vcRedistInfo) {
    if (-not [string]::IsNullOrWhiteSpace($VisualCppRedist)) {
        $preflightErrors.Add("VisualCppRedist '$VisualCppRedist' does not contain Microsoft.VC143.CRT + Microsoft.VC143.OpenMP (or the 11 VC143 CRT/OpenMP DLLs).")
    } else {
        $preflightErrors.Add("Could not locate Visual Studio x64 VC143 CRT/OpenMP redistributables automatically. Pass -VisualCppRedist pointing to VC\Redist\MSVC\<version>\x64 or an existing prepared app folder.")
    }
}

if ($preflightErrors.Count -gt 0) {
    $msg = "Package preflight failed ($($preflightErrors.Count) issue(s)). No output files were written:`n" +
           (($preflightErrors | ForEach-Object { "  - $_" }) -join "`n")
    throw $msg
}

# --- Stage clean output directory ---

if (Test-Path -LiteralPath $destFull) {
    throw "Choose a new, empty output path (already exists: $destFull)."
}

$destApp = Join-Path $destFull 'app'
$destTranslator = Join-Path $destFull 'translator'
$destModel = Join-Path $destTranslator 'model'
$destLicenses = Join-Path $destFull 'licenses'

foreach ($dir in @($destApp, $destTranslator, $destModel, $destLicenses)) {
    [System.IO.Directory]::CreateDirectory($dir) | Out-Null
}

[System.IO.File]::Copy($resolvedAppExe, (Join-Path $destApp 'kotobar.exe'), $false)
foreach ($entry in $appAssetMap.GetEnumerator()) {
    [System.IO.File]::Copy($entry.Value, (Join-Path $destApp $entry.Key), $false)
}
if ($parakeetMap.Count -gt 0) {
    $destParakeet = Join-Path $destApp 'parakeet'
    [System.IO.Directory]::CreateDirectory($destParakeet) | Out-Null
    foreach ($entry in $parakeetMap.GetEnumerator()) {
        [System.IO.File]::Copy($entry.Value, (Join-Path $destParakeet $entry.Key), $false)
    }
}
foreach ($dllPath in $speechDllPaths) {
    $dllName = Split-Path -Leaf $dllPath
    [System.IO.File]::Copy($dllPath, (Join-Path $destApp $dllName), $false)
}

[System.IO.File]::Copy($resolvedTranslatorExe, (Join-Path $destTranslator 'kotobar_pool.exe'), $false)
[System.IO.File]::Copy($onnxPath, (Join-Path $destTranslator 'onnxruntime-1.20.1.dll'), $false)
[System.IO.File]::Copy($translatorLicense, (Join-Path $destTranslator 'LICENSE'), $false)
foreach ($entry in $modelAssetMap.GetEnumerator()) {
    [System.IO.File]::Copy($entry.Value, (Join-Path $destModel $entry.Key), $false)
}

foreach ($folder in @($destApp, $destTranslator)) {
    foreach ($dllPath in $vcRedistInfo.Files) {
        $dllName = Split-Path -Leaf $dllPath
        [System.IO.File]::Copy($dllPath, (Join-Path $folder $dllName), $false)
    }
}

foreach ($entry in $licenseMap.GetEnumerator()) {
    [System.IO.File]::Copy($entry.Value, (Join-Path $destLicenses $entry.Key), $false)
}

# --- Generate reliable, space-safe, non-admin Start KotoBar.cmd ---

$startCmdLines = @(
    '@echo off'
    'setlocal'
    'set "ROOT=%~dp0"'
    'set "CHECK_ONLY=0"'
    'if /I "%~1"=="--check" set "CHECK_ONLY=1"'
    'if /I "%~1"=="--preflight" set "CHECK_ONLY=1"'
    ''
    'set "IS_X64=0"'
    'if /I "%PROCESSOR_ARCHITECTURE%"=="AMD64" set "IS_X64=1"'
    'if /I "%PROCESSOR_ARCHITEW6432%"=="AMD64" set "IS_X64=1"'
    'if not "%IS_X64%"=="1" goto :wrong_arch'
    ''
    'set "MISSING_CORE=0"'
    'set "MISSING_OPT=0"'
    'call :check_core "app\kotobar.exe"'
    'call :check_core "app\sys.dic"'
    'call :check_core "app\matrix.bin"'
    'call :check_core "app\whisper.dll"'
    'call :check_core "app\ggml.dll"'
    'call :check_core "app\ggml-base.dll"'
    'call :check_core "app\ggml-cpu.dll"'
    'call :check_core "app\vcruntime140.dll"'
    'call :check_core "app\msvcp140.dll"'
    'call :check_core "app\vcomp140.dll"'
    ''
    'call :check_opt "app\ggml-small-q5_1.bin"'
    'call :check_opt "app\silero.bin"'
    'call :check_opt "translator\kotobar_pool.exe"'
    'call :check_opt "translator\onnxruntime-1.20.1.dll"'
    'call :check_opt "translator\model\config.json"'
    'call :check_opt "translator\model\encoder_model_quantized.onnx"'
    'call :check_opt "translator\model\start.onnx"'
    'call :check_opt "translator\model\step.onnx"'
    'call :check_opt "translator\model\head.bin"'
    'call :check_opt "translator\model\source.spm"'
    'call :check_opt "translator\model\vocab.json"'
    ''
    'if not "%MISSING_CORE%"=="0" goto :missing_files'
    'if "%CHECK_ONLY%"=="1" if not "%MISSING_OPT%"=="0" goto :missing_files'
    'if "%CHECK_ONLY%"=="1" goto :check_ok'
    ''
    'if not "%MISSING_OPT%"=="0" echo Note: Starting KotoBar in degraded mode with reduced features ^(optional speech, VAD, or translation files are missing^).'
    'if not "%MISSING_OPT%"=="0" echo Keep Start KotoBar.cmd, the app folder, and the translator folder together for full captions and translation.'
    ''
    'pushd "%ROOT%" >nul 2>&1'
    'if errorlevel 1 goto :pushd_failed'
    'start "" "%ROOT%app\kotobar.exe" %*'
    'set "LAUNCH_ERR=%ERRORLEVEL%"'
    'popd >nul 2>&1'
    'if not "%LAUNCH_ERR%"=="0" goto :launch_failed'
    'exit /b 0'
    ''
    ':check_ok'
    'echo KotoBar preflight OK: "%ROOT%"'
    'exit /b 0'
    ''
    ':wrong_arch'
    'echo KotoBar requires 64-bit Windows 10 or 11 on an Intel or AMD ^(x64^) processor.'
    'echo Detected architecture: %PROCESSOR_ARCHITECTURE% %PROCESSOR_ARCHITEW6432%'
    'goto :fail'
    ''
    ':check_core'
    'if exist "%ROOT%%~1" exit /b 0'
    'if "%MISSING_CORE%"=="0" echo KotoBar cannot start because required files are missing:'
    'echo   - %~1'
    'set /a MISSING_CORE+=1'
    'exit /b 0'
    ''
    ':check_opt'
    'if exist "%ROOT%%~1" exit /b 0'
    'if "%MISSING_OPT%"=="0" if "%CHECK_ONLY%"=="1" echo KotoBar preflight found missing package files:'
    'if "%MISSING_OPT%"=="0" if not "%CHECK_ONLY%"=="1" echo Warning: Optional KotoBar files are missing:'
    'echo   - %~1'
    'set /a MISSING_OPT+=1'
    'exit /b 0'
    ''
    ':missing_files'
    'echo.'
    'set "IN_ZIP_TEMP=0"'
    'echo "%ROOT%" | findstr /I /L /C:"\Temp" /C:".zip" >nul 2>&1'
    'if not errorlevel 1 set "IN_ZIP_TEMP=1"'
    'if "%IN_ZIP_TEMP%"=="1" goto :missing_zip_temp'
    'echo Keep Start KotoBar.cmd, the app folder, and the translator folder together in the same folder.'
    'echo If files were moved or blocked by Windows, re-extract the full ZIP into a new folder'
    'echo such as Desktop or Documents and run Start KotoBar.cmd again.'
    'goto :fail'
    ''
    ':missing_zip_temp'
    'echo It looks like Start KotoBar.cmd was opened directly from inside a ZIP archive.'
    'echo Right-click the downloaded ZIP, choose "Extract All...", open the extracted folder,'
    'echo and double-click Start KotoBar.cmd there.'
    'goto :fail'
    ''
    ':pushd_failed'
    'echo Could not open the KotoBar folder:'
    'echo   "%ROOT%"'
    'echo Move the extracted KotoBar folder to a normal local folder such as Desktop or Documents and try again.'
    'goto :fail'
    ''
    ':launch_failed'
    'echo KotoBar could not start ^(exit code %LAUNCH_ERR%^).'
    'echo If Windows SmartScreen or antivirus blocked app\kotobar.exe, verify the download source'
    'echo and SHA256 checksum against SHA256SUMS.txt before running.'
    'goto :fail'
    ''
    ':fail'
    'if "%CHECK_ONLY%"=="1" exit /b 1'
    'if "%KOTOBAR_NO_PAUSE%"=="1" exit /b 1'
    'echo.'
    'pause'
    'exit /b 1'
)
[System.IO.File]::WriteAllText((Join-Path $destFull 'Start KotoBar.cmd'), ($startCmdLines -join "`r`n") + "`r`n", [System.Text.Encoding]::ASCII)

# --- Generate READ ME FIRST.txt ---

$runtimeLine = if ($isGpu) {
    'This package includes optional NVIDIA GPU acceleration (requires Pro activation, a compatible NVIDIA GPU and driver; use the CPU package on other PCs).'
} else {
    'This package uses the CPU. Caption speed varies and may lag behind speech.'
}

$readmeText = @"
KOTOBAR BETA 9 - WINDOWS

1. Right-click the downloaded ZIP and choose Extract All.
2. Open the extracted folder and double-click Start KotoBar.cmd.
3. Choose Launch bar. Wait for Ready, play Japanese audio, and click Listen.

Do not run Start KotoBar.cmd directly from inside the ZIP preview window.
Keep Start KotoBar.cmd, app, and translator together in any normal folder (no admin rights needed).
Paths with spaces (such as Desktop or Documents) are supported.
Run "Start KotoBar.cmd --check" in Command Prompt to verify required files without launching.
No Python, Rust, account, API key, or model download is needed.
Windows 10/11 64-bit on an Intel or AMD processor is required.
$runtimeLine
It has not been validated on every Windows computer.

Drag the left side of the toolbar to move captions.
Use minus and plus to resize text.
Ctrl + Alt + K hides or restores the toolbar.
The three-dot menu shows the alternative shortcut if necessary.
Confirmed captions only reduces changing drafts.
Stop ends listening. Choose Home on the bar to return. Close Home to exit.
Close KotoBar and delete the extracted folder to uninstall.

Audio and translation are processed locally.
Recognition, English meanings, and matching colors can be wrong.
Other audio on your default playback device can also be captured.

This beta is unsigned. If Windows SmartScreen warns you, verify the download came from
https://github.com/zaidansr/kiku/releases and compare its SHA256 checksum against SHA256SUMS.txt.
Only run the app if you trust its source.

Third-party notices are in licenses, app, and translator/model.

Your first session

Open Start KotoBar.cmd or app/kotobar.exe to see Home.
Finish or skip the introduction. Choose Quick tour on Home to replay it.
Choose Launch bar, Flashcards, or Revision.

Click Record on the bar to save confirmed captions as text. The number beside
Save counts lines. Click Save to finish the transcript and keep listening.
Stop ends both. Open Transcripts on Home for revision, flashcards or a quiz.
View text file opens the local copy in %LOCALAPPDATA%\Kiku\Transcripts.
You can delete sessions in Transcripts. They remain after uninstall.

Keep audio clips is separate and off by default. Enable it on Home before
launching the bar. Audio on means clips are being saved.
KotoBar saves short clips for confirmed captions, including any other sound playing
on the same device. Unrecognized speech and unfinished captions may be missed.
Choose Home on the bar to stop listening and return. This resets the recording switch.

In Revision, use Audio clips to replay or delete a clip. Switch the source at the top
left to cycle through available recordings, recent captions, and six samples.
In Flashcards, reveal the answer and choose Study again or Got it.
Practice in Quiz mode with English meanings or hiragana.

Recordings and captions stay in %LOCALAPPDATA%\Kiku\Revision on this PC until
deleted. The limit is 1,000 saved clips. Remove them in Revision or delete the
Revision folder after closing KotoBar. Removing the app alone leaves clips in place.

Study at your own pace

Click the star to bookmark the current caption. Click again to remove it.
On Home, choose Bookmarks to practice saved words. KotoBar remembers ratings
on this PC and brings words back for review. Extra practice is available
after you finish the words due today.

In Transcripts, type Japanese, hiragana, romaji or English to search.
Press Enter to read a match or Esc to clear the search. When reading a
session normally, use the arrow keys to move between phrases and parts.
Return to Home or Transcripts to save your place. Use Start over to reset it.
Searching and checking a phrase during a quiz leave your place unchanged.

To make a deck, select a session or Bookmarks and choose Export flashcards.
Each distinct phrase becomes a card. In Anki, import the .tsv file as Basic
cards with Tab as the separator. Column 1 is the front and 2 is the back.
An exported copy stays where you saved it, even if you delete the session.

Keyboard controls

Home         Tab or arrows to move, Enter or Space to choose.
Flashcards   Space reveals. 1 studies again, 2 opens the phrase, 3 means Got it.
Quiz         1 to 4 answer. P opens the phrase or returns. Enter advances.
             M switches between English meanings and hiragana.
Results      R retries missed words. N starts a new round.
"@
[System.IO.File]::WriteAllText((Join-Path $destFull 'READ ME FIRST.txt'), ($readmeText -replace "`r?`n", "`r`n"), [System.Text.Encoding]::ASCII)

# --- Post-packaging validation ---

if (Test-Path -LiteralPath $ValidatorScript -PathType Leaf) {
    $valArgs = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', $ValidatorScript, '-Path', $destFull)
    if ($isGpu) { $valArgs += '-AllowGpu' }
    & powershell.exe @valArgs
    if ($LASTEXITCODE -ne 0) {
        throw "Packaged output failed validation: $destFull"
    }
}

# --- Optional ZIP + SHA256SUMS.txt creation ---

if (-not [string]::IsNullOrWhiteSpace($zipFull)) {
    if (-not (Test-Path -LiteralPath $zipDir -PathType Container)) {
        [System.IO.Directory]::CreateDirectory($zipDir) | Out-Null
    }
    if (Test-Path -LiteralPath $zipFull) {
        throw "ZipPath already exists: $zipFull. Choose a new ZIP output path."
    }
    if (Test-Path -LiteralPath $sumPath) {
        throw "Checksum file already exists: $sumPath. Choose a fresh output directory for -ZipPath so existing SHA256SUMS.txt is not overwritten."
    }

    Add-Type -AssemblyName System.IO.Compression
    Add-Type -AssemblyName System.IO.Compression.FileSystem

    $rootLeaf = Split-Path -Leaf $destFull
    $filesToZip = @(Get-ChildItem -LiteralPath $destFull -File -Recurse | Sort-Object FullName)
    $zipStream = [System.IO.File]::Open($zipFull, [System.IO.FileMode]::CreateNew)
    try {
        $archive = New-Object System.IO.Compression.ZipArchive($zipStream, [System.IO.Compression.ZipArchiveMode]::Create, $false)
        try {
            foreach ($f in $filesToZip) {
                $rel = $f.FullName.Substring($destFull.Length).TrimStart('\').Replace('\', '/')
                $entryName = "$rootLeaf/$rel"
                $entry = $archive.CreateEntry($entryName, [System.IO.Compression.CompressionLevel]::Fastest)
                $inStream = [System.IO.File]::OpenRead($f.FullName)
                try {
                    $outStream = $entry.Open()
                    try {
                        $inStream.CopyTo($outStream)
                    } finally {
                        $outStream.Dispose()
                    }
                } finally {
                    $inStream.Dispose()
                }
            }
        } finally {
            $archive.Dispose()
        }
    } finally {
        $zipStream.Dispose()
    }

    # Verify ZIP readability and entry count
    $verifyArchive = [System.IO.Compression.ZipFile]::OpenRead($zipFull)
    try {
        if ($verifyArchive.Entries.Count -ne $filesToZip.Count) {
            throw "ZIP entry count mismatch: expected $($filesToZip.Count), got $($verifyArchive.Entries.Count)."
        }
    } finally {
        $verifyArchive.Dispose()
    }

    $hash = (Get-FileHash -LiteralPath $zipFull -Algorithm SHA256).Hash.ToLowerInvariant()
    $zipLeaf = Split-Path -Leaf $zipFull
    $sumBytes = [System.Text.Encoding]::ASCII.GetBytes("$hash  $zipLeaf`n")
    $sumStream = [System.IO.File]::Open($sumPath, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
    try {
        $sumStream.Write($sumBytes, 0, $sumBytes.Length)
    } finally {
        $sumStream.Dispose()
    }
    Write-Host "OK: Created $zipFull ($($filesToZip.Count) files, SHA256: $hash)"
    Write-Host "OK: Wrote $sumPath"
}
