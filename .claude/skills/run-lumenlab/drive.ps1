# Starts Lumen Lab with throwaway settings, runs the steps, saves screenshots and closes it, or leaves it
# open with -KeepOpen.
# See SKILL.md for the steps. Windows and PowerShell 7 only.
param(
    [string]$Steps = 'shot start',
    [string]$Size = '',
    [string]$State = '',
    [string[]]$Patterns = @(),
    [string]$Exe = '',
    [switch]$Build,
    [switch]$KeepOpen
)
$ErrorActionPreference = 'Stop'
$root = Resolve-Path "$PSScriptRoot/../../.."
$work = "$root/target/run-lumenlab"
$shots = "$work/shots"
$drive = $Exe ? (Resolve-Path $Exe).Path : "$work/lumenlab-drive.exe"
$built = "$root/target/release/lumenlab.exe"

Add-Type -AssemblyName System.Drawing, UIAutomationClient, UIAutomationTypes
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class Win {
    public struct Rect { public int L, T, R, B; }
    public struct Pt { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] public static extern bool ScreenToClient(IntPtr h, ref Pt p);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int w, int t, uint flags);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    static void Mouse(IntPtr h, uint m, int held, int x, int y) { PostMessage(h, m, (IntPtr)held, (IntPtr)((y << 16) | (x & 0xFFFF))); Thread.Sleep(50); }
    public static void Move(IntPtr h, int x, int y) { Mouse(h, 0x200, 0, x, y); }
    public static void Drag(IntPtr h, int x, int y, int u, int v) {
        Move(h, x, y); Mouse(h, 0x201, 1, x, y);
        if (x != u || y != v) for (int i = 1; i <= 8; i++) Mouse(h, 0x200, 1, x + (u - x) * i / 8, y + (v - y) * i / 8);
        Mouse(h, 0x202, 0, u, v);
        // The window only redraws on input.
        for (int i = 1; i < 5; i++) Move(h, u + i, v);
    }
    public static void Key(IntPtr h, int vk) { PostMessage(h, 0x100, (IntPtr)vk, (IntPtr)1); Thread.Sleep(30); PostMessage(h, 0x101, (IntPtr)vk, (IntPtr)unchecked((int)0xC0000001)); Thread.Sleep(30); }
}
'@
[void][Win]::SetProcessDPIAware()

$keys = @{ tab = 9; enter = 13; escape = 27; space = 32; left = 37; up = 38; right = 39; down = 40 }

# The order in the Panels menu, after its three layouts: `PanelId::all` in lumenlab-core.
$panels = 'Source', 'Music', 'Looks', 'Output', 'Pattern files', 'Pattern', 'Mirror', 'Bend', 'Repeat', 'Place', 'Color', 'Finish', 'Motion'

$open = $null
if ([Threading.Mutex]::TryOpenExisting('Local\LumenLabSingleInstanceMutex', [ref]$open)) {
    $open.Dispose()
    throw 'Lumen Lab is already open, and only one copy can run. Ask the user to close it.'
}
if ($Build) {
    cargo build --release -p lumenlab-app --manifest-path "$root/Cargo.toml"
    if ($LASTEXITCODE) { throw 'The build failed.' }
}
if (-not $Exe -and -not (Test-Path $built)) { throw 'No release build yet. Run again with -Build.' }

New-Item -ItemType Directory -Force $shots | Out-Null
# What somebody does in an app that stays open is theirs, so it gets a folder that no later run erases.
$data = $KeepOpen ? "$work/kept/$(Get-Date -Format 'yyyy-MM-dd-HHmmss')" : "$work/data"
if (Test-Path $data) { Remove-Item -Recurse -Force $data }
New-Item -ItemType Directory -Force "$data/LumenLab", "$data/home/Videos", "$data/home/Desktop", "$data/home/Documents" | Out-Null
if ($State) { Copy-Item $State "$data/LumenLab/lumen-storage.json" }
if ($Patterns) {
    New-Item -ItemType Directory -Force "$data/LumenLab/patterns" | Out-Null
    Copy-Item $Patterns "$data/LumenLab/patterns"
}
# A copy, so that the next build is not blocked.
if (-not $Exe) { Copy-Item $built $drive -Force }

$env:APPDATA = (Resolve-Path $data).Path
$env:USERPROFILE = (Resolve-Path "$data/home").Path
if (-not $env:RUST_LOG) { $env:RUST_LOG = 'info' }
# An app that stays open keeps its log with its settings, as the next run writes its own.
$logs = $KeepOpen ? $data : $work
$app = Start-Process $drive -PassThru -RedirectStandardError "$logs/app.log" -RedirectStandardOutput "$logs/app.out"

function Get-Buttons {
    $all = [Windows.Automation.AutomationElement]::FromHandle($script:h).FindAll('Descendants', [Windows.Automation.Condition]::TrueCondition)
    foreach ($e in $all) {
        $c = $e.Current
        $r = $c.BoundingRectangle
        # The window's own title bar buttons have a class or an id; the app's controls do not.
        if (-not $c.Name -or $r.IsEmpty -or $c.AutomationId) { continue }
        $p = New-Object Win+Pt
        $p.X = $r.X + $r.Width / 2; $p.Y = $r.Y + $r.Height / 2
        [void][Win]::ScreenToClient($script:h, [ref]$p)
        [pscustomobject]@{ Name = $c.Name; X = $p.X; Y = $p.Y }
    }
}

function Test-Button([string]$name) { [bool](Get-Buttons | Where-Object Name -EQ $name) }

function Wait-Button([string]$name, [bool]$there) {
    foreach ($i in 1..30) {
        if ((Test-Button $name) -eq $there) { return }
        Start-Sleep -Milliseconds 100
    }
    throw "Waited 3 seconds for '$name' to $($there ? 'show' : 'go away')."
}

function Send-Click([int]$x, [int]$y) {
    $r = New-Object Win+Rect
    [void][Win]::GetClientRect($h, [ref]$r)
    if ($x -ge $r.R -or $y -ge $r.B) { throw "$x,$y is outside the window, which is $($r.R)x$($r.B)." }
    [Win]::Drag($h, $x, $y, $x, $y)
    Start-Sleep -Milliseconds 500
}

function Save-Shot([string]$name) {
    $r = New-Object Win+Rect
    [void][Win]::GetClientRect($h, [ref]$r)
    $b = New-Object Drawing.Bitmap $r.R, $r.B
    $g = [Drawing.Graphics]::FromImage($b)
    $dc = $g.GetHdc()
    $ok = [Win]::PrintWindow($h, $dc, 3)
    $g.ReleaseHdc($dc); $g.Dispose()
    $b.Save("$shots/$name.png"); $b.Dispose()
    if (-not $ok) { throw 'Windows could not take the picture.' }
    "saved $((Resolve-Path "$shots/$name.png").Path)"
}

function Invoke-Step([string]$step) {
    $verb, $rest = $step -split '\s+', 2
    switch ($verb) {
        'shot' { Save-Shot $rest }
        'list' { Get-Buttons | ForEach-Object { "$($_.Name)  ($($_.X),$($_.Y))" } }
        'wait' { Start-Sleep -Milliseconds ([double]$rest * 1000) }
        'click' {
            if ($rest -match '^(\d+),(\d+)$') { $x, $y = [int]$Matches[1], [int]$Matches[2] }
            else {
                $nth = 1
                if ($rest -match '^(.*\S)\s+#(\d+)$') { $rest, $nth = $Matches[1], [int]$Matches[2] }
                $found = @(Get-Buttons | Where-Object Name -EQ $rest)
                if ($nth -lt 1 -or $found.Count -lt $nth) { throw "No button '$rest' #$nth. The step 'list' shows them all." }
                $x, $y = $found[$nth - 1].X, $found[$nth - 1].Y
            }
            Send-Click $x $y
        }
        'panel' {
            $at = $panels.ToLower().IndexOf("$rest".ToLower())
            if ($at -lt 0) { throw "No panel '$rest'. There are: $($panels -join ', ')" }
            $name = $panels[$at]
            $was = Test-Button "Close $name"
            # The entries of the menu have no name for Windows, so this goes by their order.
            if (-not (Test-Button 'Everything')) { Invoke-Step 'click Panels' }
            Wait-Button 'Everything' $true
            foreach ($i in 1..($at + 3)) { [Win]::Key($h, $keys.down) }
            [Win]::Key($h, $keys.enter)
            Wait-Button "Close $name" (-not $was)
            [Win]::Key($h, $keys.escape)
            Wait-Button 'Everything' $false
        }
        'hover' {
            if ($rest -notmatch '^(\d+),(\d+)$') { throw "hover needs x,y" }
            foreach ($i in 0..4) { [Win]::Move($h, [int]$Matches[1] + $i, [int]$Matches[2]) }
            Start-Sleep -Milliseconds 500
        }
        'drag' {
            if ($rest -notmatch '^(\d+),(\d+)\s+(\d+),(\d+)$') { throw "drag needs x,y x,y" }
            [Win]::Drag($h, [int]$Matches[1], [int]$Matches[2], [int]$Matches[3], [int]$Matches[4])
            Start-Sleep -Milliseconds 500
        }
        'key' {
            $name, $times = $rest -split '\s+', 2
            $vk = if ($keys.ContainsKey($name)) { $keys[$name] }
            elseif ($name -match '^[a-z0-9]$') { [int][char]$name.ToUpper() }
            else { throw "Unknown key '$name'" }
            foreach ($i in 1..[int]($times ?? 1)) { [Win]::Key($h, $vk) }
            Start-Sleep -Milliseconds 500
        }
        'size' {
            $w, $t = $rest -split 'x'
            [void][Win]::SetWindowPos($h, [IntPtr]::Zero, 0, 0, [int]$w, [int]$t, 0x16)
            Start-Sleep 1
        }
        default { throw "Unknown step '$step'" }
    }
}

$isDone = $false
try {
    $h = [IntPtr]::Zero
    $until = (Get-Date).AddSeconds(30)
    while ($true) {
        if ($app.HasExited) { throw "The app closed at the start. See $logs/app.log" }
        $app.Refresh()
        $h = $app.MainWindowHandle
        if ($h -ne [IntPtr]::Zero -and @(Get-Buttons).Count) { break }
        if ((Get-Date) -gt $until) { throw 'The app did not get ready in 30 seconds.' }
        Start-Sleep -Milliseconds 200
    }
    if ($Size) { Invoke-Step "size $Size" }
    # The welcome covers everything on a first launch.
    if (-not $State) { Invoke-Step 'key escape' }
    foreach ($step in $Steps -split ';' | ForEach-Object Trim | Where-Object { $_ }) {
        if ($app.HasExited) { throw "The app closed before '$step'. See $logs/app.log" }
        Invoke-Step $step
    }
    if ($app.HasExited) { throw "The app closed after the last step. See $logs/app.log" }
    $isDone = $true
}
finally {
    # Only after all steps went well. Otherwise nobody would know of it.
    if ($KeepOpen -and $isDone) {
        "The app stays open. Its settings and saved looks: $((Resolve-Path "$data/LumenLab").Path)"
    }
    elseif (-not $app.HasExited) { Stop-Process -Id $app.Id; $app.WaitForExit() }
    Select-String "$logs/app.log" -Pattern 'panick| ERROR ' | ForEach-Object Line
}
