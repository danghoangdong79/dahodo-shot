# Packs dahodo-shot.exe into an unsigned MSIX for the Microsoft Store (the Store signs it).
# Needs the Windows SDK. Example: ./build.ps1 -Exe ../../target/release/dahodo-shot.exe -Out dist
param(
    [Parameter(Mandatory)] [string] $Exe,
    [string] $Out = "dist",
    # Without the Partner Center identity the package can only be used for testing.
    [string] $Name,
    [string] $Publisher,
    [string] $PublisherName
)
$ErrorActionPreference = "Stop"
if (-not $Name) { $Name = "Dahodo.DahodoShot.Test" }
if (-not $Publisher) { $Publisher = "CN=Dahodo Shot Test" }
if (-not $PublisherName) { $PublisherName = "Dahodo" }

$root = Resolve-Path "$PSScriptRoot/../.."
$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1 -ExpandProperty DirectoryName

# The Store refuses versions that start with 0, so 0.8.16 is packed as 1.8.16.0 and 1.0.0 as 2.0.0.0.
$cargo = Select-String "$root/Cargo.toml" -Pattern '^version = "(\d+)\.(\d+)\.(\d+)"'
$major, $minor, $patch = $cargo.Matches[0].Groups[1..3].Value
$version = "$([int]$major + 1).$minor.$patch.0"

New-Item -ItemType Directory -Force $Out | Out-Null
$Out = Resolve-Path $Out
$stage = Join-Path $Out "stage"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory "$stage/Assets" | Out-Null
Copy-Item $Exe "$stage/dahodo-shot.exe"

$esc = { param($s) [Security.SecurityElement]::Escape($s) }
$manifest = (Get-Content -Raw -Encoding utf8 "$PSScriptRoot/AppxManifest.xml").
    Replace("{NAME}", (& $esc $Name)).Replace("{PUBLISHER}", (& $esc $Publisher)).
    Replace("{PUBLISHER_NAME}", (& $esc $PublisherName)).Replace("{VERSION}", $version)
[IO.File]::WriteAllText("$stage/AppxManifest.xml", $manifest)

# Every logo comes from assets/shot.ico: its own frame when there is one, else the 256 px one.
Add-Type -AssemblyName System.Drawing
$ico = [IO.File]::ReadAllBytes("$root/assets/shot.ico")
$frames = @{}
for ($i = 0; $i -lt [BitConverter]::ToUInt16($ico, 4); $i++) {
    $at = 6 + 16 * $i
    $size = if ($ico[$at]) { [int]$ico[$at] } else { 256 }
    $data = New-Object IO.MemoryStream(, $ico[([BitConverter]::ToInt32($ico, $at + 12))..([BitConverter]::ToInt32($ico, $at + 12) + [BitConverter]::ToInt32($ico, $at + 8) - 1)])
    $frames[$size] = [Drawing.Image]::FromStream($data)
}
function Save-Logo([string] $file, [int] $canvas, [int] $icon) {
    $bmp = New-Object Drawing.Bitmap $canvas, $canvas
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.InterpolationMode = "HighQualityBicubic"
    $g.PixelOffsetMode = "HighQuality"
    $src = if ($frames.ContainsKey($icon)) { $frames[$icon] } else { $frames[256] }
    $o = [int](($canvas - $icon) / 2)
    $g.DrawImage($src, (New-Object Drawing.Rectangle $o, $o, $icon, $icon))
    $g.Dispose()
    $bmp.Save("$stage/Assets/$file.png", [Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
}
foreach ($s in 100, 200) {
    Save-Logo "StoreLogo.scale-$s" (50 * $s / 100) (50 * $s / 100)
    Save-Logo "Square44x44Logo.scale-$s" (44 * $s / 100) (44 * $s / 100)
    Save-Logo "Square150x150Logo.scale-$s" (150 * $s / 100) (96 * $s / 100)
}
foreach ($t in 16, 24, 32, 48, 256) {
    foreach ($form in "", "_altform-unplated", "_altform-lightunplated") {
        Save-Logo "Square44x44Logo.targetsize-$t$form" $t $t
    }
}

function Invoke-Sdk([string] $tool) {
    & "$sdk\$tool" @args | Out-Host
    if ($LASTEXITCODE) { throw "$tool failed: $LASTEXITCODE" }
}
Invoke-Sdk makepri.exe createconfig /cf "$Out/priconfig.xml" /dq en-US /o
# By default the 200% logos go to a second file that only a bundle would use. Keep one file.
[xml] $pri = Get-Content "$Out/priconfig.xml"
[void] $pri.resources.RemoveChild($pri.resources.SelectSingleNode("packaging"))
$pri.Save("$Out/priconfig.xml")
Invoke-Sdk makepri.exe new /pr $stage /cf "$Out/priconfig.xml" /mn "$stage/AppxManifest.xml" /of "$stage/resources.pri" /o
$msix = Join-Path $Out "dahodo-shot-store-x64.msix"
Invoke-Sdk makeappx.exe pack /d $stage /p $msix /o
Write-Host "Packed $Name $version -> $msix"
