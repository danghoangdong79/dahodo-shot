# Installs a test-signed copy of the package and checks that it runs as a Store app.
# Trusts a throw-away certificate: run it on a build machine, not on your own PC.
param([string] $Out = "dist")
$ErrorActionPreference = "Stop"
$Out = Resolve-Path $Out
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\signtool.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty DirectoryName
[xml] $manifest = Get-Content "$Out/stage/AppxManifest.xml"
$id = $manifest.Package.Identity

$cert = New-SelfSignedCertificate -Type CodeSigningCert -Subject $id.Publisher -CertStoreLocation Cert:\CurrentUser\My
Export-Certificate -Cert $cert -FilePath "$Out/test.cer" | Out-Null
Import-Certificate "$Out/test.cer" -CertStoreLocation Cert:\LocalMachine\TrustedPeople | Out-Null
Copy-Item "$Out/dahodo-shot-store-x64.msix" "$Out/test-signed.msix" -Force
& "$sdk\signtool.exe" sign /fd SHA256 /sha1 $cert.Thumbprint "$Out/test-signed.msix"
if ($LASTEXITCODE) { throw "signtool failed" }

if ($PSVersionTable.PSEdition -eq "Core") { Import-Module Appx -UseWindowsPowerShell -WarningAction SilentlyContinue }
Add-AppxPackage "$Out/test-signed.msix"
$pkg = Get-AppxPackage $id.Name
Write-Host "Installed $($pkg.PackageFullName)"
$exe = Join-Path $pkg.InstallLocation "dahodo-shot.exe"

function Start-Packaged([string] $arguments) {
    Invoke-CommandInDesktopPackage -PackageFamilyName $pkg.PackageFamilyName -AppId App -Command "cmd.exe" -Args "/c $arguments"
}
function Test-Autostart([string] $change, [string] $expect) {
    $log = "$Out/autostart.txt"
    Remove-Item $log, "$log.done" -ErrorAction SilentlyContinue
    Start-Packaged "`"`"$exe`" --autostart $change > `"$log`" 2>&1 & call echo exit code %^errorlevel% > `"$log.done`"`""
    for ($i = 0; $i -lt 100 -and -not (Test-Path "$log.done"); $i++) { Start-Sleep -Milliseconds 200 }
    $got = "$(Get-Content -Raw $log)".Trim()
    Write-Host "--autostart $change => $got ($(Get-Content "$log.done"))"
    if ($got -ne $expect) { throw "expected: $expect" }
}
Test-Autostart "" "store=true autostart=false"
Test-Autostart "on" "store=true autostart=true"
Test-Autostart "" "store=true autostart=true"
Test-Autostart "off" "store=true autostart=false"
$run = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -ErrorAction SilentlyContinue
if ($run.DahodoShot) { throw "the package wrote a Run value" }

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition @"
[DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, IntPtr t);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
"@
function Save-Screen([string] $name) {
    $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
    [Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
    $bmp.Save("$Out/$name.png")
}
function Get-Window([string] $class) { [Win.Api]::FindWindow($class, [IntPtr]::Zero) }
function Wait-Window([string] $class, [bool] $open, [string] $what) {
    for ($i = 0; $i -lt 50 -and ((Get-Window $class) -ne 0) -ne $open; $i++) { Start-Sleep -Milliseconds 200 }
    if (((Get-Window $class) -ne 0) -ne $open) { Save-Screen "failed"; throw "$what (window $class)" }
    Write-Host "OK: $what"
}
function Close-Settings { [void][Win.Api]::PostMessage((Get-Window $settings), 0x10, 0, 0); Wait-Window $settings $false "Settings closes" }
$settings = "DahodoShotSmoothSettingsV71"
$start = "shell:AppsFolder\$($pkg.PackageFamilyName)!App"

# Open it the way the Start menu does: Settings shows up and the tray app stays.
Start-Process $start
Wait-Window $settings $true "opening the app shows Settings"
$tray = Get-Process dahodo-shot
if ($tray.Path -ne $exe) { throw "not started from the package" }
Start-Sleep 2
Save-Screen "settings"
Close-Settings
Start-Process $start
Wait-Window $settings $true "opening it again shows Settings again"
Close-Settings
if (@(Get-Process dahodo-shot).Count -ne 1) { throw "expected one tray app" }

# Pictures of the tray menu and the editor, to look at after a change in drawing.
function Close-Window([string] $class) { [void][Win.Api]::PostMessage((Get-Window $class), 0x10, 0, 0); Wait-Window $class $false "it closes" }
$menu = "DahodoShotSmoothTrayMenuV1"
[void][Win.Api]::PostMessage((Get-Window "DahodoShotTrayHost"), 0x42A, 0, 0x205)
Wait-Window $menu $true "right-clicking the tray icon opens the menu"
Start-Sleep 1
Save-Screen "tray-menu"
Close-Window $menu
$editor = "DahodoShotSmoothGlassV62"
$sample = Resolve-Path "$PSScriptRoot/../../docs/images/prices.png"
Start-Packaged "`"`"$exe`" --open `"$sample`"`""
Wait-Window $editor $true "the editor opens"
Start-Sleep 2
Save-Screen "editor"
Close-Window $editor
Get-Process dahodo-shot | Stop-Process
Start-Sleep 1

# At sign-in it stays in the tray. PrtSc reaches it once Windows lets go of the key.
Set-ItemProperty "HKCU:\Control Panel\Keyboard" PrintScreenKeyForSnippingEnabled 0 -Type DWord
Start-Packaged "`"`"$exe`" --startup`""
Wait-Window "DahodoShotTrayHost" $true "started with --startup"
Start-Sleep 2
if ((Get-Window $settings) -ne 0) { throw "a start at sign-in opened a window" }
[Win.Api]::keybd_event(0x2C, 0, 0, [UIntPtr]::Zero); [Win.Api]::keybd_event(0x2C, 0, 2, [UIntPtr]::Zero)
Wait-Window "DahodoShotOverlayClassV8" $true "PrtSc starts a capture"

Get-Process dahodo-shot | Stop-Process
Remove-AppxPackage $pkg.PackageFullName
Write-Host "Store package OK"
