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

# Open it the way the Start menu does: the tray app has to stay up.
Start-Process "shell:AppsFolder\$($pkg.PackageFamilyName)!App"
Start-Sleep 5
$tray = Get-Process dahodo-shot
Write-Host "Tray app: $($tray.Path)"
if ($tray.Path -ne $exe) { throw "not started from the package" }
Start-Packaged "`"`"$exe`" --settings`""
Start-Sleep 4
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$bmp = New-Object Drawing.Bitmap $b.Width, $b.Height
[Drawing.Graphics]::FromImage($bmp).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
$bmp.Save("$Out/settings.png")

Get-Process dahodo-shot | Stop-Process
Remove-AppxPackage $pkg.PackageFullName
Write-Host "Store package OK"
