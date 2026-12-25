# Reúne en THIRD-PARTY-LICENSES.txt las licencias de las librerías que van dentro del programa.
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
Set-Location $repo
$used = cargo tree -p nibshot -e normal --prefix none --offline --target x86_64-pc-windows-msvc --format '{p}' |
    ForEach-Object { ($_ -split ' ')[0, 1] -join ' ' } | Sort-Object -Unique
$packages = (cargo metadata --offline --filter-platform x86_64-pc-windows-msvc --format-version 1 | ConvertFrom-Json).packages |
    Where-Object { $_.source -and $used -contains "$($_.name) v$($_.version)" } | Sort-Object name, version
$texts = [ordered]@{}
$missing = @()
foreach ($p in $packages) {
    $id = "$($p.name) $($p.version) ($($p.license))"
    $files = @(Get-ChildItem (Split-Path $p.manifest_path) -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE)' })
    if (-not $files) { $missing += "$id $($p.repository)" }
    foreach ($f in $files) {
        $text = ([IO.File]::ReadAllText($f.FullName) -replace "`r", '').Trim()
        if (-not $texts.Contains($text)) { $texts[$text] = New-Object Collections.Generic.List[string] }
        if (-not $texts[$text].Contains($id)) { $texts[$text].Add($id) }
    }
}
$out = New-Object Text.StringBuilder
[void]$out.Append("Nibshot includes the following open source libraries.`n")
foreach ($e in $texts.GetEnumerator()) {
    [void]$out.Append("`n$('=' * 78)`n$($e.Value -join "`n")`n$('-' * 78)`n$($e.Key)`n")
}
if ($missing) { [void]$out.Append("`n$('=' * 78)`nPublished without a license file; under the license shown:`n$($missing -join "`n")`n") }
[IO.File]::WriteAllText("$repo\THIRD-PARTY-LICENSES.txt", $out.ToString())
"$(@($packages).Count) librerías, $($texts.Count) textos, sin archivo: $($missing.Count)"
$missing
