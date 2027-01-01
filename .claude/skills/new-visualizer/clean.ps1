# Lists what can be made again in the folder of a finished pattern, and deletes it after a yes.
# clean.ps1 patterns.local/<name>           lists it and deletes nothing
# clean.ps1 patterns.local/<name> -Delete   deletes exactly what the last list named
# Nothing in patterns.local is in Git, so what is deleted is gone. PowerShell 7 only.
param([Parameter(Mandatory)][string]$Folder, [switch]$Delete)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path $Folder).Path.TrimEnd('\')
if ((Split-Path (Split-Path $root) -Leaf) -ne 'patterns.local') { throw "$root is not a folder of one pattern in patterns.local." }
$list = Join-Path $root 'cleanup.json'

function Get-Size($files) { [long]($files | Measure-Object Length -Sum).Sum }
function Format-Size([long]$bytes) { $bytes -ge 1GB ? ('{0:n1} GB' -f ($bytes / 1GB)) : ('{0:n1} MB' -f ($bytes / 1MB)) }
# Never through a link, as what is behind it belongs to somebody else.
function Get-Files([string]$at) {
    Get-ChildItem -LiteralPath $at -Force | Where-Object { -not ($_.Attributes -band [IO.FileAttributes]::ReparsePoint) } | ForEach-Object {
        if ($_.PSIsContainer) { Get-Files $_.FullName } else { $_ }
    }
}

if ($Delete) {
    if (-not (Test-Path $list)) { throw 'There is no list yet. Run this without -Delete first and show it to the user.' }
    $gone = 0L; $skipped = 0
    foreach ($row in Get-Content $list -Raw | ConvertFrom-Json) {
        $path = [IO.Path]::GetFullPath((Join-Path $root $row.Path))
        if (-not $path.StartsWith("$root\")) { throw "$path is outside the folder." }
        $file = Get-Item -LiteralPath $path -Force -ErrorAction SilentlyContinue
        # Somebody has changed it since the yes.
        if (-not $file -or $file.Length -ne $row.Length -or $file.LastWriteTimeUtc.Ticks -ne $row.Time) { $skipped++; continue }
        Remove-Item -LiteralPath $path -Force
        $gone += $row.Length
    }
    # Folders that are empty now, the deepest first.
    Get-ChildItem $root -Directory -Recurse -Force | Sort-Object { $_.FullName.Length } -Descending |
        Where-Object { -not (Get-ChildItem -LiteralPath $_.FullName -Force) } | Remove-Item -Force
    Remove-Item $list
    "Deleted $(Format-Size $gone).$($skipped ? " Left $skipped files that were changed or gone since the list." : '')"
    return
}

# What the workbench makes. A folder with one of these holds results. It never makes a JPG, so those stay.
$made = '^(beside|sheet|faders|views|long-end|still-\d+)\.png$|^clip\.mp4$'
$pictures = '.png', '.mp4'
# The workbench makes a study and its shapes again from the photos.
$studies = '^(study-\d+\.png|shapes-\d+\.svg)$'

$all = @(Get-Files $root | Where-Object FullName -NE $list)
$builds = @($all | Where-Object Name -EQ 'CACHEDIR.TAG' | ForEach-Object { "$($_.DirectoryName)\" })
$results = @($all | Where-Object Name -Match $made | ForEach-Object DirectoryName | Sort-Object -Unique)
# One good still and the last clip stay. The one beside the photo says the most.
$isStill = { $_.Name -match '^still-\d+\.png$' }
$keep = @(
    $all | Where-Object $isStill | Sort-Object LastWriteTime | Select-Object -Last 1
    $all | Where-Object Name -EQ 'beside.png' | Sort-Object LastWriteTime | Select-Object -Last 1
    $all | Where-Object { $_.Extension -eq '.mp4' -and $_.DirectoryName -in $results } | Sort-Object LastWriteTime | Select-Object -Last 1
) | ForEach-Object FullName

$rows = foreach ($file in $all) {
    $in = $file.FullName
    $why = ''
    $does = if ($builds | Where-Object { $in.StartsWith($_) }) { $why = 'Build'; 'Remove' }
    elseif ($in -in $keep) { $why = 'Last still or clip'; 'Keep' }
    elseif ($file.Extension -in '.lumenpattern', '.wgsl', '.md', '.rs', '.py', '.ps1', '.sh', '.toml' -or $file.Name -like 'lumen-storage*.json') { $why = 'Pattern, code, notes or settings'; 'Keep' }
    elseif ($file.Name -match $studies) { $why = 'Study of the photos'; 'Remove' }
    elseif ($file.Extension -in $pictures -and $file.DirectoryName -in $results) { $why = $file.Extension -eq '.mp4' ? 'Older clip' : 'Still, sheet or frame'; 'Remove' }
    elseif ($file.Extension -in '.pcm', '.f32', '.wav') { $why = 'Sound made for a clip'; 'Remove' }
    elseif ($file.Extension -in '.exe', '.pdb') { $why = 'Build'; 'Remove' }
    elseif ($file.Extension -in '.png', '.jpg', '.jpeg', '.webp', '.mp4', '.mov') { $why = 'Photos and other pictures'; 'Keep' }
    else { $why = 'Not recognized'; 'Keep' }
    [pscustomobject]@{ Does = $does; Why = $why; Path = $in.Substring($root.Length + 1); Length = $file.Length; Time = $file.LastWriteTimeUtc.Ticks }
}
$remove = @($rows | Where-Object Does -EQ 'Remove')
"$(Split-Path $root -Leaf): $(Format-Size (Get-Size $rows)), of which $(Format-Size (Get-Size $remove)) can go"
foreach ($does in 'Remove', 'Keep') {
    "`n$does"
    $rows | Where-Object Does -EQ $does | Group-Object Why | Sort-Object { Get-Size $_.Group } -Descending | ForEach-Object {
        "  $($_.Name): $($_.Count) files, $(Format-Size (Get-Size $_.Group))"
        # Clips and what stays go by name, all else by folder, as hundreds of names don't help anybody.
        $byName = $_.Name -in 'Older clip', 'Last still or clip', 'Photos and other pictures'
        $parts = $_.Group | Group-Object { $byName ? $_.Path : ((Split-Path $_.Path) -replace '^$', '(top folder)' -replace '(^|\\)target\\.*', '$1target') }
        $parts | Sort-Object { Get-Size $_.Group } -Descending | Select-Object -First 20 | ForEach-Object { "    $($_.Name)  $(Format-Size (Get-Size $_.Group))" }
        if (@($parts).Count -gt 20) { "    and $(@($parts).Count - 20) more" }
    }
}
ConvertTo-Json @($remove | Select-Object Path, Length, Time) | Set-Content $list
"`nNothing was deleted. The whole list is in $list"
