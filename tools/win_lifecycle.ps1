# Windows 安装生命周期验收脚本：备份 → 升级/重装/卸载 → 校验 → 可回滚备份。
# 用法（管理员 PowerShell 或 SSH 远程）：
#   powershell -NoProfile -ExecutionPolicy Bypass -File tools\win_lifecycle.ps1 `
#       -Setup dist\Zime-2.1.1-setup.exe -Mode check|upgrade|cycle [-BackupRoot E:\test\zime-lifecycle-backup]
# 说明：cycle 会卸载并干净重装；升级/卸载前均备份 Program Files\Zime 与 %LOCALAPPDATA%\Zime。
param(
  [Parameter(Mandatory=$true)][string]$Setup,
  [ValidateSet('check','upgrade','cycle')][string]$Mode = 'check',
  [string]$InstallDir = 'C:\Program Files\Zime',
  [string]$UserData = "$env:LOCALAPPDATA\Zime",
  [string]$BackupRoot = 'E:\test\zime-lifecycle-backup',
  [switch]$KeepBackup,
  [switch]$SkipTSFLoadCheck
)
$ErrorActionPreference = 'Stop'
function Sha256($p) { (Get-FileHash $p -Algorithm SHA256).Hash.ToLower() }
function PeMachine($p) {
  $fs = [IO.File]::OpenRead($p); $br = New-Object IO.BinaryReader($fs)
  try { $null = $fs.Seek(0x3C, [IO.SeekOrigin]::Begin); $pe = $br.ReadInt32(); $null = $fs.Seek($pe + 4, [IO.SeekOrigin]::Begin); return ('0x{0:X4}' -f $br.ReadUInt16()) }
  finally { $fs.Close() }
}
function Get-ZimeVersion {
  Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*','HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
    Where-Object { $_.DisplayName -match 'Zime' } | Select-Object -First 1 -ExpandProperty DisplayVersion
}
function Backup-State($tag) {
  $dir = Join-Path $BackupRoot $tag
  if (Test-Path $dir) { Remove-Item $dir -Recurse -Force }
  New-Item -ItemType Directory -Path $dir -Force | Out-Null
  if (Test-Path $InstallDir) { robocopy $InstallDir (Join-Path $dir 'ProgramFiles-Zime') /E /NFL /NDL /NJH /NJS | Out-Null }
  if (Test-Path $UserData) { robocopy $UserData (Join-Path $dir 'LocalAppData-Zime') /E /NFL /NDL /NJH /NJS | Out-Null }
  # 记录用户文件清单，后续只校验原有文件未丢失（运行日志/词频会正常变化）
  $map = @{}
  if (Test-Path $UserData) { Get-ChildItem $UserData -Recurse -File -ErrorAction SilentlyContinue | ForEach-Object { $map[$_.FullName.Substring($UserData.Length)] = $_.Length } }
  $map | ConvertTo-Json | Set-Content (Join-Path $dir 'user_files.json') -Encoding UTF8
  return $dir
}
function Verify-State($tag, $backupDir) {
  $script:zime_fail = 0
  function Check($cond, $msg) { if ($cond) { Write-Host "  [PASS] $msg" } else { Write-Host "  [FAIL] $msg"; $script:zime_fail++ } }
  $ver = Get-ZimeVersion
  Write-Host "[$tag] version=$ver"
  Check ($ver -and $ver -eq (Split-Path $Setup -Leaf).Replace('Zime-','').Replace('-setup.exe','')) "注册版本号匹配安装包"
  Check (Test-Path "$InstallDir\zime-server.exe") "zime-server.exe 存在"
  Check (Test-Path "$InstallDir\zime-setup.exe") "卸载程序存在"
  Check (Test-Path "$InstallDir\zime_tsf_probe.dll") "64 位 TSF DLL 存在"
  Check (Test-Path "$InstallDir\x86\zime_tsf_probe.dll") "32 位 TSF DLL 存在"
  if (Test-Path "$InstallDir\zime_tsf_probe.dll") { Check ((PeMachine "$InstallDir\zime_tsf_probe.dll") -eq '0x8664') "64 位 DLL PE=0x8664" }
  if (Test-Path "$InstallDir\x86\zime_tsf_probe.dll") { Check ((PeMachine "$InstallDir\x86\zime_tsf_probe.dll") -eq '0x014C') "32 位 DLL PE=0x014C" }
  $run = (Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).Zime
  Check ($run -and ($run -match 'zime-server\.exe.*--autostart')) "开机自启已登记"
  if (-not $SkipTSFLoadCheck) {
    # 用 64 位/32 位 PowerShell 分别加载对应 DLL，验证导出 DllGetClassObject
    $probe = @'
Add-Type @"
using System; using System.Runtime.InteropServices;
public class P { [DllImport("kernel32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr LoadLibraryW(string p); [DllImport("kernel32.dll", CharSet=CharSet.Ansi)] public static extern IntPtr GetProcAddress(IntPtr h, string n); [DllImport("kernel32.dll")] public static extern bool FreeLibrary(IntPtr h); public static bool Ok(string p){ var h=LoadLibraryW(p); if(h==IntPtr.Zero) return false; var r=GetProcAddress(h,"DllGetClassObject")!=IntPtr.Zero; FreeLibrary(h); return r; } }
"@
Write-Host ([P]::Ok($args[0]))
'@
    $tmp = Join-Path $env:TEMP ("zime_ps_probe_" + [guid]::NewGuid().ToString('N') + ".ps1")
    Set-Content $tmp $probe -Encoding UTF8
    try {
      $o64 = & "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $tmp "$InstallDir\zime_tsf_probe.dll" 2>$null
      $o32 = & "$env:SystemRoot\SysWOW64\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File $tmp "$InstallDir\x86\zime_tsf_probe.dll" 2>$null
      Check (($o64 -join '').Trim() -eq 'True') "64 位 DLL 可加载且导出 DllGetClassObject"
      Check (($o32 -join '').Trim() -eq 'True') "32 位 DLL 可加载且导出 DllGetClassObject"
    } finally { Remove-Item $tmp -ErrorAction SilentlyContinue }
  }
  if ($backupDir) {
    $old = Get-Content (Join-Path $backupDir 'user_files.json') -Raw | ConvertFrom-Json
    $missing = 0
    foreach ($prop in $old.PSObject.Properties) { if (-not (Test-Path (Join-Path $UserData $prop.Name))) { $missing++ } }
    Check ($missing -eq 0) "用户数据原文件无丢失（missing=$missing）"
  }
  Write-Host "[$tag] RESULT FAIL=$script:zime_fail"
  return $script:zime_fail
}

$Setup = (Resolve-Path $Setup).Path
Write-Output "setup=$Setup size=$((Get-Item $Setup).Length) sha256=$(Sha256 $Setup)"
$verBefore = Get-ZimeVersion
Write-Output "before_version=$verBefore mode=$Mode"

if ($Mode -eq 'check') {
  $backup = Backup-State ('check-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
  $f = Verify-State 'check' $backup
  exit $f
}

$backup = Backup-State ("$Mode-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
Write-Output "backup=$backup"
if ($Mode -eq 'cycle') {
  Write-Output '--- uninstall'
  $un = Join-Path $InstallDir 'zime-setup.exe'
  if (Test-Path $un) { $up = Start-Process -FilePath $un -ArgumentList '--uninstall','/S' -PassThru; [void]$up.WaitForExit(60000) }
  for ($i=0; $i -lt 45; $i++) { Start-Sleep -Seconds 1; if (-not (Get-ZimeVersion)) { break } }
  Write-Output "after_uninstall_version=$(Get-ZimeVersion)"
  Write-Output '--- clean install'
  $p = Start-Process -FilePath $Setup -ArgumentList '/S' -PassThru; [void]$p.WaitForExit(180000); Write-Output "install_exit=$($p.ExitCode)"
} else {
  Write-Output '--- upgrade /S /UPDATE'
  $p = Start-Process -FilePath $Setup -ArgumentList '/S','/UPDATE' -PassThru; [void]$p.WaitForExit(180000); Write-Output "upgrade_exit=$($p.ExitCode)"
}
Start-Sleep -Seconds 2
$f = Verify-State $Mode $backup
if (-not $KeepBackup) { Write-Output "backup_kept=$backup (保留用于手工回滚，确认后可删除)" }
exit $f
