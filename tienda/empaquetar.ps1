# Crea el paquete para la Microsoft Store en target\tienda. Con -Rapido no vuelve a compilar.
# La firma la pone la Store al publicarlo.
param([switch]$Rapido)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
$salida = "$repo\target\tienda"
$carpeta = "$salida\paquete"
Set-Location $repo

function Invoke-Tool($exe, $arguments) {
    & $exe @arguments
    if ($LASTEXITCODE -ne 0) { throw "$exe falló ($LASTEXITCODE)" }
}

if (-not $Rapido) {
    # Sin las rutas de este PC dentro del programa.
    $cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
    $flags = '-C', 'target-feature=+crt-static', "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$repo=nibshot"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
    $previo = $ErrorActionPreference; $ErrorActionPreference = 'Continue'
    & cargo build --release -p nibshot --target-dir "$salida\compilado"
    $ErrorActionPreference = $previo
    if ($LASTEXITCODE -ne 0) { throw 'la compilación falló' }
}

if (Test-Path $carpeta) { Remove-Item $carpeta -Recurse -Force }
New-Item -ItemType Directory "$carpeta\Assets" -Force | Out-Null
Copy-Item "$salida\compilado\release\nibshot.exe", "$PSScriptRoot\AppxManifest.xml", "$repo\LICENSE", "$repo\THIRD-PARTY-LICENSES.txt" $carpeta
Copy-Item "$PSScriptRoot\textos\*" $carpeta -Recurse

# Iconos en todos los tamaños que usa Windows, a partir del de la app.
Add-Type -AssemblyName System.Drawing
$logo = [Drawing.Image]::FromFile("$repo\crates\app\assets\icono.png")
function Write-Icon($name, [int]$side, $part) {
    $bitmap = New-Object Drawing.Bitmap $side, $side
    $g = [Drawing.Graphics]::FromImage($bitmap)
    $g.InterpolationMode = 'HighQualityBicubic'
    $g.PixelOffsetMode = 'HighQuality'
    $inner = [single]($side * $part)
    $edge = [single](($side - $inner) / 2)
    $g.DrawImage($logo, $edge, $edge, $inner, $inner)
    $g.Dispose()
    $bitmap.Save("$carpeta\Assets\$name.png", [Drawing.Imaging.ImageFormat]::Png)
    $bitmap.Dispose()
}
foreach ($scale in 100, 125, 150, 200, 400) {
    Write-Icon "StoreLogo.scale-$scale" ([math]::Ceiling(50 * $scale / 100)) 1
    Write-Icon "Square44x44Logo.scale-$scale" (44 * $scale / 100) 1
    Write-Icon "Square150x150Logo.scale-$scale" ([math]::Ceiling(150 * $scale / 100)) 0.6
}
foreach ($side in 16, 20, 24, 32, 40, 48, 64, 256) {
    foreach ($form in '', '_altform-unplated', '_altform-lightunplated') {
        Write-Icon "Square44x44Logo.targetsize-$side$form" $side 1
    }
}
$logo.Dispose()

$kit = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" | Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
$pri = "$($kit.DirectoryName)\makepri.exe"
$config = "$salida\priconfig.xml"
Invoke-Tool $pri @('createconfig', '/cf', $config, '/dq', 'en-US', '/pv', '10.0.0', '/o') | Out-Null
# Sin esto crea un archivo por idioma y tamaño, que solo sirve para paquetes divididos.
[xml]$xml = Get-Content $config
$node = $xml.resources.SelectSingleNode('packaging')
if ($node) { [void]$xml.resources.RemoveChild($node); $xml.Save($config) }
Invoke-Tool $pri @('new', '/pr', $carpeta, '/cf', $config, '/mn', "$carpeta\AppxManifest.xml", '/of', "$carpeta\resources.pri", '/o') | Out-Null
# Los textos ya van dentro de resources.pri.
Get-ChildItem "$PSScriptRoot\textos" | ForEach-Object { Remove-Item "$carpeta\$($_.Name)" -Recurse }

[xml]$manifest = Get-Content "$carpeta\AppxManifest.xml"
$file = "$salida\Nibshot_$($manifest.Package.Identity.Version)_x64.msix"
Invoke-Tool $kit.FullName @('pack', '/d', $carpeta, '/p', $file, '/o') | Select-Object -Last 2
Get-FileHash $file | Select-Object Hash, Path | Format-List
