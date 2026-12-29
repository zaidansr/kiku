param([Parameter(Mandatory)]$Bundle,[string]$Compiler='makensis.exe')
$ErrorActionPreference='Stop'
$root=(Resolve-Path $Bundle).Path
& "$PSScriptRoot\validate-windows-package.ps1" -Path $root
$output=Join-Path (Split-Path $root) 'KotoBarSetup.exe'
$install=New-TemporaryFile
$remove=New-TemporaryFile
$installLines=@()
$removeLines=@()
try {
 foreach($dir in 'app','licenses','translator','translator\model'){
  $installLines += ('SetOutPath "$INSTDIR\'+$dir+'"')
  foreach($file in Get-ChildItem -LiteralPath (Join-Path $root $dir) -File){
   $installLines += ('File "' + $file.FullName + '"')
   $removeLines += ('Delete "$INSTDIR\'+$dir+'\'+$file.Name+'"')
  }
 }
 foreach($dir in 'translator\model','translator','licenses','app'){
  $removeLines += ('RMDir "$INSTDIR\'+$dir+'"')
 }
 $installLines | Set-Content $install -Encoding UTF8
 $removeLines | Set-Content $remove -Encoding UTF8
 & $Compiler /V2 "/DOUTPUT=$output" "/DINSTALL_FILES=$install" "/DREMOVE_FILES=$remove" "$PSScriptRoot\setup.nsi"
 if($LASTEXITCODE){throw 'NSIS build failed'}
 Get-FileHash $output
} finally {
 Remove-Item -LiteralPath $install.FullName,$remove.FullName
}
