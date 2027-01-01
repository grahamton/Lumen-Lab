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

# Only files with a name that the workbench gives are deleted. Whatever else is there, even beside a result,
# can be a photo or a recording of the user, so it stays. A name that the workbench gets has to be added here.
$pictures = '^(beside|sheet|faders|views|long-end|still-\d+)\.png$'
$studies = '^(study-\d+\.png|shapes-\d+\.svg)$'
$sounds = '^(sound\.pcm|song\.f32)$'
$media = '.png', '.jpg', '.jpeg', '.webp', '.gif', '.heic', '.tif', '.tiff', '.bmp', '.svg', '.mp4', '.mov', '.mkv', '.webm', '.avi',
    '.wav', '.mp3', '.m4a', '.flac', '.ogg', '.aac', '.aif', '.aiff', '.pcm', '.f32'

$all = @(Get-Files $root | Where-Object FullName -NE $list)
$builds = @($all | Where-Object Name -EQ 'CACHEDIR.TAG' | ForEach-Object { "$($_.DirectoryName)\" })
# It always saves a sheet with a clip. A clip without one is somebody else's.
$clips = @($all | Where-Object { $_.Name -eq 'clip.mp4' -and (Test-Path -LiteralPath "$($_.DirectoryName)\sheet.png") } | ForEach-Object FullName)
# One good still and the last clip stay. The one beside the photo says the most.
$isStill = { $_.Name -match '^still-\d+\.png$' }
$keep = @(
    $all | Where-Object $isStill | Sort-Object LastWriteTime | Select-Object -Last 1
    $all | Where-Object Name -EQ 'beside.png' | Sort-Object LastWriteTime | Select-Object -Last 1
    $all | Where-Object { $_.FullName -in $clips } | Sort-Object LastWriteTime | Select-Object -Last 1
) | ForEach-Object FullName

$rows = foreach ($file in $all) {
    $in = $file.FullName
    $why = ''
    $does = if ($builds | Where-Object { $in.StartsWith($_) }) { $why = 'Build'; 'Remove' }
    elseif ($in -in $keep) { $why = 'Last still or clip'; 'Keep' }
    elseif ($file.Extension -in '.lumenpattern', '.wgsl', '.md', '.rs', '.py', '.ps1', '.sh', '.toml' -or $file.Name -like 'lumen-storage*.json') { $why = 'Pattern, code, notes or settings'; 'Keep' }
    elseif ($file.Name -match $studies) { $why = 'Study of the photos'; 'Remove' }
    elseif ($in -in $clips) { $why = 'Older clip'; 'Remove' }
    elseif ($file.Name -match $pictures) { $why = 'Still or sheet'; 'Remove' }
    elseif ($file.Name -match $sounds) { $why = 'Sound made for a clip'; 'Remove' }
    elseif ($file.Extension -in $media) { $why = 'Other pictures, videos and sounds'; 'Keep' }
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
        $byName = $_.Name -in 'Older clip', 'Last still or clip', 'Other pictures, videos and sounds'
        $most = $byName ? [int]::MaxValue : 20
        $parts = $_.Group | Group-Object { $byName ? $_.Path : ((Split-Path $_.Path) -replace '^$', '(top folder)' -replace '(^|\\)target\\.*', '$1target') }
        $parts | Sort-Object { Get-Size $_.Group } -Descending | Select-Object -First $most | ForEach-Object { "    $($_.Name)  $(Format-Size (Get-Size $_.Group))" }
        if (@($parts).Count -gt $most) { "    and $(@($parts).Count - $most) more" }
    }
}
ConvertTo-Json @($remove | Select-Object Path, Length, Time) | Set-Content $list
"`nNothing was deleted. The whole list is in $list"
