@echo off
setlocal
cd /d "%~dp0"
set "REGKEY=HKLM\Software\Classes\CLSID\{8E8E0C4E-3B6E-4C7E-9E2B-4D5A5F1C7A01}"
set "FIRST="

rem 已注册过就只部署新 DLL，不需要管理员；首次才提权写注册表
reg query "%REGKEY%" >nul 2>&1
if %errorlevel% equ 0 goto :build

net session >nul 2>&1
if %errorlevel% neq 0 (
  echo 首次使用：注册输入法需要管理员权限，正在请求提权...
  powershell -NoProfile -Command "Start-Process -FilePath '%~f0' -Verb RunAs"
  exit /b
)
set "FIRST=1"

:build
rem MSVC 工具链（rustup 默认），只需把 cargo 加进 PATH
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
echo [1/2] 编译探针 DLL、注册器与服务进程...
cargo build -p zime-tsf-probe -p zime-ctl -p zime-server -p zime-settings || exit /b 1
echo [2/2] 部署...
if defined FIRST (
  "%~dp0target\debug\zime-ctl.exe" install "%~dp0target\debug\zime_tsf_probe.dll" || exit /b 1
) else (
  "%~dp0target\debug\zime-ctl.exe" deploy "%~dp0target\debug\zime_tsf_probe.dll" || exit /b 1
)
echo.
echo 完成。已开着的老程序仍加载旧 DLL，请关掉重开；Win+空格 切到「Zime 输入法」测试。
echo 一键验收：target\debug\zime-ctl.exe e2e    日志：zime-ctl logs
echo 设置界面：target\debug\zime-settings.exe    安装包：python tools\pack.py（产物在 dist\）
pause
