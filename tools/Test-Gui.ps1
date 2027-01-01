# Exercise the built Win32 dialog using an isolated per-run settings directory.
param(
    [switch]$MeasureIdle,
    [ValidateSet('EditorOnly','AnyUnbound','Disconnected','ConnectedUnregistered')][string]$DeviceState='AnyUnbound',
    [string]$Executable
)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
if(!$Executable){$Executable=Join-Path $project 'target/release/g321-control-gui.exe'}
$Executable=(Resolve-Path -LiteralPath $Executable).Path
$temp=New-Item -Type Directory -Path (Join-Path $project ('target/gui-test/'+[guid]::NewGuid().ToString('N')))
# Keep fixture files and application state out of the real preset locations.
$appDir=New-Item -ItemType Directory -Path (Join-Path $temp 'app')
$fixtureDir=New-Item -ItemType Directory -Path (Join-Path $appDir 'preset')
Copy-Item -LiteralPath $Executable -Destination (Join-Path $appDir 'g321-control-gui.exe')
$dbPath=Join-Path $temp 'G321 Control/presets.json'
$stock=@('Default','Presence + Treble','Bass Boost','Talking','Gaming')
foreach($name in $stock){
    Copy-Item -LiteralPath (Join-Path $project ('preset/'+$name+'.json')) -Destination $fixtureDir.FullName
}

if(!('G321Dialog' -as [type])){
Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class G321Dialog {
    [DllImport("user32")] public static extern IntPtr GetDlgItem(IntPtr h,int id);
    [DllImport("user32",CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h,int m,IntPtr w,IntPtr l);
    [DllImport("user32",EntryPoint="SendMessageW",CharSet=CharSet.Unicode)] public static extern IntPtr Read(IntPtr h,int m,IntPtr w,StringBuilder b);
    [DllImport("user32",EntryPoint="SendMessageW",CharSet=CharSet.Unicode)] public static extern IntPtr Write(IntPtr h,int m,IntPtr w,string s);
    [DllImport("user32")] public static extern bool IsWindowEnabled(IntPtr h);
    [DllImport("user32")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32")] public static extern bool PostMessage(IntPtr h,int m,IntPtr w,IntPtr l);
    [DllImport("user32",CharSet=CharSet.Unicode)] public static extern int RegisterWindowMessage(string text);
    [DllImport("user32")] public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint flags);
    [StructLayout(LayoutKind.Sequential)] public struct Rect {public int left,top,right,bottom;}
    [DllImport("user32")] public static extern bool GetWindowRect(IntPtr h,out Rect r);
    [DllImport("user32")] public static extern IntPtr GetWindow(IntPtr h,uint command);
    public static IntPtr Question(IntPtr owner){
        IntPtr answer=IntPtr.Zero;
        EnumWindows(delegate(IntPtr h,IntPtr l){
            if(GetWindow(h,4)==owner && GetDlgItem(h,6)!=IntPtr.Zero){answer=h;return false;}return true;
        },IntPtr.Zero);
        return answer;
    }
    public delegate bool Visit(IntPtr h,IntPtr l);
    [DllImport("user32")] static extern bool EnumWindows(Visit v,IntPtr l);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr h,out int pid);
    public static IntPtr Window(int pid) {
        IntPtr result=IntPtr.Zero;
        EnumWindows(delegate(IntPtr h,IntPtr l){int p;GetWindowThreadProcessId(h,out p);
            if(p==pid && GetDlgItem(h,203)!=IntPtr.Zero){result=h;return false;}return true;},IntPtr.Zero);
        return result;
    }
}
"@
}
function Control([int]$id){
    $ctrl=[G321Dialog]::GetDlgItem($h,$id)
    if($ctrl -eq [intptr]0){throw "Missing dialog control: $id"}
    $ctrl
}
function Label([int]$id){$s=[Text.StringBuilder]::new(512);[void][G321Dialog]::Read((Control $id),13,[intptr]512,$s);$s.ToString()}
function Edit([int]$id,[string]$s){[void][G321Dialog]::Write((Control $id),12,[intptr]0,$s)}
function Click([int]$id){[void][G321Dialog]::SendMessage((Control $id),245,[intptr]0,[intptr]0)}
function Slide([int]$id,[int]$position){
    # TBM_SETPOS + WM_VSCROLL emulate changing one native vertical trackbar.
    [void][G321Dialog]::SendMessage((Control $id),0x405,[intptr]1,[intptr]$position)
    [void][G321Dialog]::SendMessage($h,0x115,[intptr]5,(Control $id))
}
function Count-Bands{[G321Dialog]::SendMessage((Control 209),326,[intptr]0,[intptr]0).ToInt32()}
function Assert($ok,$msg){if(!$ok){throw $msg}}
function Wait-For([scriptblock]$condition,[string]$reason){
    for($i=0;$i -lt 100;$i++){
        if($app.HasExited){throw "GUI exited: $reason"}
        if(& $condition){return}
        Start-Sleep -Milliseconds 50
    }
    throw "Timed out: $reason"
}
function Db-Stamp([string]$path=$dbPath){
    if(!(Test-Path -LiteralPath $path)){return 'absent'}
    $meta=Get-Item -LiteralPath $path
    "$($meta.LastWriteTimeUtc.Ticks):$((Get-FileHash -LiteralPath $path).Hash)"
}
function Confirm-Click([int]$id,[bool]$yes){
    # The button invokes a modal dialog, so a synchronous BM_CLICK would block.
    Assert ([G321Dialog]::PostMessage((Control $id),245,[intptr]0,[intptr]0)) "Cannot click $id"
    Wait-For { [G321Dialog]::Question($h) -ne [intptr]0 } "confirmation for $id"
    $q=[G321Dialog]::Question($h)
    $answer=if($yes){6}else{7}
    [void][G321Dialog]::SendMessage([G321Dialog]::GetDlgItem($q,$answer),245,[intptr]0,[intptr]0)
    Wait-For { [G321Dialog]::Question($h) -eq [intptr]0 -and [G321Dialog]::IsWindowEnabled($h) } 'dismiss dialog'
}
function Choose-Preset([string]$name){
    $n=[G321Dialog]::SendMessage((Control 217),395,[intptr]0,[intptr]0).ToInt32()
    for($i=0;$i -lt $n;$i++){
        $s=[Text.StringBuilder]::new(512)
        [void][G321Dialog]::Read((Control 217),393,[intptr]$i,$s)
        if($s.ToString() -eq $name -or $s.ToString().EndsWith(" / $name") -or $s.ToString() -eq "내 프리셋 · $name"){
            [void][G321Dialog]::SendMessage((Control 217),390,[intptr]$i,[intptr]0)
            [void][G321Dialog]::SendMessage($h,273,[intptr]((1 -shl 16) -bor 217),(Control 217))
            Assert ((Label 231).Contains($name)) "Single selection did not load $name"
            return
        }
    }
    throw "Preset not found: $name ($n rows)"
}

function Test-ButtonGrid {
    # Compare the native rectangles, not one hard-coded DPI or theme.
    $boxes=@{}
    foreach($id in 202,225,228,220,219,226,227,221,233,234,210,211,208){
        $r=[G321Dialog+Rect]::new()
        Assert ([G321Dialog]::IsWindowVisible((Control $id)) -and [G321Dialog]::GetWindowRect((Control $id),[ref]$r)) "Button $id missing in advanced view"
        $boxes[$id]=$r
        if($id -eq 202){$w=$r.right-$r.left; $height=$r.bottom-$r.top}
        Assert ([Math]::Abs($r.right-$r.left-$w) -le 1 -and [Math]::Abs($r.bottom-$r.top-$height) -le 1) "Inconsistent action size: $id"
    }
    foreach($pair in @(@(202,225),@(228,220),@(219,226),@(227,221),@(233,234),@(210,211))){
        $a=$boxes[$pair[0]]
        $b=$boxes[$pair[1]]
        Assert ($a.top -eq $b.top -and $a.right -lt $b.left) "Misaligned action row: $pair"
    }
    foreach($id in 234,211,208){Assert ($boxes[$id].right -eq $boxes[225].right) "Right edge: $id"}
    foreach($id in 226,221){Assert ($boxes[$id].right -eq $boxes[220].right) "Preset edge: $id"}
    "PASS: 13 uniform action buttons on aligned rows ($w x $height)"
}
function Read-Graph([string]$name){
    # An owner-drawn control can be mid-paint when a cross-process click returns.
    # Do not compare an incomplete trace or treat it as a flattened response.
    for($attempt=1;$attempt -le 4;$attempt++){
        Start-Sleep -Milliseconds 150
        [void][G321Dialog]::SendMessage($h,0,[intptr]0,[intptr]0)
        $frame=Capture-Graph $name
        if($frame.Span -ge 0.65*$frame.Width){return $frame}
    }
    throw "Incomplete $name graph: rows=$($frame.Rows) span=$($frame.Span)/$($frame.Width), gain=$(Label 215), state=$(Label 231), capture=$temp"
}
function Capture-Graph([string]$name){
    Add-Type -AssemblyName System.Drawing
    $rect=[G321Dialog+Rect]::new()
    [void][G321Dialog]::GetWindowRect($h,[ref]$rect)
    $bmp=[Drawing.Bitmap]::new(($rect.right-$rect.left),($rect.bottom-$rect.top),[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    try{
        $g=[Drawing.Graphics]::FromImage($bmp)
        try{$dc=$g.GetHdc();try{Assert ([G321Dialog]::PrintWindow($h,$dc,2)) 'Window capture failed'}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
        $bmp.Save((Join-Path $temp "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
        $target=[Drawing.Color]::FromArgb(160,223,169).ToArgb()
        # Compare only the curve pixels, not labels, focus, or the blinking caret.
        $points=[Collections.Generic.List[int]]::new()
        $left=$bmp.Width
        $right=0
        $rows=0
        for($y=0;$y -lt $bmp.Height;$y++){
            $start=$points.Count
            for($x=0;$x -lt $bmp.Width;$x+=4){
                if($bmp.GetPixel($x,$y).ToArgb() -eq $target){
                    $points.Add($y*$bmp.Width+$x)
                    $left=[Math]::Min($left,$x)
                    $right=[Math]::Max($right,$x)
                }
            }
            if($points.Count -gt $start){$rows++}
        }
        $graph=[G321Dialog+Rect]::new()
        Assert ([G321Dialog]::GetWindowRect((Control 204),[ref]$graph)) 'Graph size unavailable'
        [pscustomobject]@{Rows=$rows;Trace=($points -join ',');Span=($right-$left);Width=($graph.right-$graph.left)}
    }finally{$bmp.Dispose()}
}
function Launch([string]$profileRoot=$temp.FullName) {
    $start=[Diagnostics.ProcessStartInfo]::new()
    $start.FileName=Join-Path $appDir 'g321-control-gui.exe'
    $start.WorkingDirectory=$temp.FullName
    $start.UseShellExecute=$false
    $start.WindowStyle='Normal'
    $start.EnvironmentVariables['LOCALAPPDATA']=$profileRoot
    # Keep device queries enabled, but never request a live endpoint write
    # or an elevated application window during this offline regression.
    $start.EnvironmentVariables['G321_TEST_NO_PUBLISH']='1'
    $script:h=[intptr]0
    $script:app=[Diagnostics.Process]::Start($start)
    for($i=0;$i -lt 100;$i++){
        $script:h=[G321Dialog]::Window($app.Id)
        if($h -ne [intptr]0 -and [G321Dialog]::IsWindowVisible($h)){return}
        if($app.HasExited){throw 'GUI exited during startup'}
        Start-Sleep -Milliseconds 100
    }
    throw 'GUI not found'
}
function Close-App {
    Assert ([G321Dialog]::PostMessage($h,16,[intptr]0,[intptr]0)) 'WM_CLOSE failed'
    Assert ($app.WaitForExit(5000) -and $app.ExitCode -eq 0) 'GUI did not exit normally'
}
function Test-Minimize {
    # Send SC_MINIMIZE to our own test window. No shell button clicks or mouse movement.
    [void][G321Dialog]::SendMessage($h,0x112,[intptr]0xf020,[intptr]0)
    Wait-For { ![G321Dialog]::IsWindowVisible($h) -or [G321Dialog]::IsIconic($h) } 'minimize'
    if(![G321Dialog]::IsWindowVisible($h)){
        # Send a simulated taskbar recreation to this dialog only. Do not
        # restart Explorer or broadcast anything to other applications.
        $created=[G321Dialog]::RegisterWindowMessage('TaskbarCreated')
        Assert ($created -ge 0xc000) 'TaskbarCreated message not registered'
        [void][G321Dialog]::SendMessage($h,$created,[intptr]0,[intptr]0)
        Assert (![G321Dialog]::IsWindowVisible($h)) 'Tray icon not recovered after TaskbarCreated'
        # v4 carries packed screen coordinates in wParam, and the icon ID
        # (1) plus NIN_SELECT (WM_USER) in lParam. Not a visual shell test.
        $select=[intptr]((1 -shl 16) -bor 0x0400)
        Assert ([G321Dialog]::PostMessage($h,0x8020,[intptr]0x03450234,$select)) 'v4 callback failed'
        Wait-For { [G321Dialog]::IsWindowVisible($h) -and ![G321Dialog]::IsIconic($h) } 'v4 tray restore'
        [void][G321Dialog]::SendMessage($h,0x112,[intptr]0xf020,[intptr]0)
        Wait-For { ![G321Dialog]::IsWindowVisible($h) } 'second tray minimize'
        Assert ([G321Dialog]::PostMessage($h,0x8020,[intptr]1,[intptr]0x0202)) 'legacy callback failed'
        $result='PASS: simulated TaskbarCreated, v4 and legacy tray callbacks'
    }else{
        [void][G321Dialog]::SendMessage($h,0x112,[intptr]0xf120,[intptr]0)
        $result='SKIP: tray icon unavailable; restored ordinary minimized window'
    }
    Wait-For { [G321Dialog]::IsWindowVisible($h) -and ![G321Dialog]::IsIconic($h) } 'restore'
    $result
}
try{
    Launch
    for($i=0;$i -lt 100 -and (Label 203) -like '*조회 중*';$i++){Start-Sleep -Milliseconds 100}
    $battery=Label 201
    $status=Label 203
    $disconnected=$status -match '장치 없음|연결 안 됨|미연결'
    $unregistered=$status -match '미등록|등록 안 됨'
    switch($DeviceState){
        EditorOnly { Assert ($status -notlike '*조회 중*') 'Device query timed out' }
        Disconnected {Assert $disconnected "Expected disconnected G321, got $status"}
        ConnectedUnregistered {Assert $unregistered "Expected unregistered G321, got $status"}
        default {Assert ($disconnected -or $unregistered) "Expected disconnected or unregistered G321, got $status"}
    }
    Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'Publish enabled without APO'
    Assert ((Label 225) -eq '실시간 적용 시작') 'Unbound editor does not explain how to start live EQ'
    Assert ([G321Dialog]::IsWindowVisible((Control 229)) -and [G321Dialog]::IsWindowEnabled((Control 229))) 'Preset name field is inaccessible in the main window'
    Assert ((Label 219) -eq '프리셋 저장' -and [G321Dialog]::IsWindowEnabled((Control 219))) 'Named preset action is not clear or available'
    Assert ([G321Dialog]::IsWindowVisible((Control 226)) -and [G321Dialog]::IsWindowVisible((Control 227))) 'Preset import/export is hidden'
    # WM_GETICON: both title-bar (ICON_SMALL) and task-switcher (ICON_BIG).
    foreach($size in 0,1){
        Assert ([G321Dialog]::SendMessage($h,0x007F,[intptr]$size,[intptr]0) -ne [intptr]0) "Missing window icon: $size"
    }
    'PASS: small and large window icons'
    [void](Capture-Graph 'workspace-default')
    Assert ((Count-Bands) -eq 0 -and (Label 231) -like '*Default*') 'First run not neutral'
    foreach($removed in @(218,222,223)){
        Assert ([G321Dialog]::GetDlgItem($h,$removed) -eq [intptr]0) "Redundant preset button $removed"
    }
    Assert ((Label 224) -notlike '*편집기에*') 'Startup triggered a preset load'
    Assert (![G321Dialog]::IsWindowVisible((Control 213))) 'Advanced controls visible on startup'
    $hz=@('60 Hz','150 Hz','400 Hz','1 kHz','2.4 kHz','15 kHz')
    for($i=0;$i -lt 6;$i++){
        Assert ([G321Dialog]::IsWindowVisible((Control (241+$i)))) "Band $i missing"
        Assert ((Label (251+$i)) -eq $hz[$i] -and (Label (261+$i)) -eq '0 dB') "Initial slider $i mislabeled"
    }
    Assert (![G321Dialog]::IsWindowVisible((Control 247))) 'Unexpected extra band'
    if($MeasureIdle){
        # Include a full 120-second refresh cycle, after startup and before any edits.
        $app.Refresh()
        $cpu=$app.TotalProcessorTime
        $watch=[Diagnostics.Stopwatch]::StartNew()
        $samples=while($watch.Elapsed.TotalSeconds -lt 125){
            Start-Sleep -Seconds 1
            $app.Refresh()
            [pscustomobject]@{WorkingSet=$app.WorkingSet64;PrivateBytes=$app.PrivateMemorySize64}
        }
        $ms=($app.TotalProcessorTime-$cpu).TotalMilliseconds
        $watch.Stop()
        $ws=$samples | Measure-Object WorkingSet -Minimum -Maximum -Average
        $priv=$samples | Measure-Object PrivateBytes -Minimum -Maximum -Average
        [pscustomobject]@{ElapsedSeconds=$watch.Elapsed.TotalSeconds;CpuMs=$ms;SingleCorePercent=100*$ms/$watch.Elapsed.TotalMilliseconds;Samples=$samples.Count;WorkingSetMean=$ws.Average;WorkingSetMin=$ws.Minimum;WorkingSetMax=$ws.Maximum;PrivateMean=$priv.Average;PrivateMin=$priv.Minimum;PrivateMax=$priv.Maximum} | ConvertTo-Json
    }
    if($disconnected){
        # WM_DEVICECHANGE / DBT_DEVNODES_CHANGED for this test dialog only.
        # This exercises invalidation and re-query, not a physical USB hotplug.
        [void][G321Dialog]::SendMessage($h,0x219,[intptr]7,[intptr]0)
        Assert ((Label 203) -like '*조회 중*') 'Device change did not clear stale status'
        Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'Publish enabled during refresh'
        Wait-For { (Label 203) -eq $status } 'return to disconnected after device notification'
        Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'Publish enabled after disconnected refresh'
        'PASS: simulated device notification refreshed disconnected state'
    }
    Assert ((Db-Stamp) -eq 'absent') 'Unexpected save on startup'
    Test-Minimize
    Slide 245 21
    Assert ((Count-Bands) -eq 6 -and (Label 265) -eq '+1.5 dB') 'Slider failed to materialize a six-band draft'
    Assert ((Db-Stamp) -eq 'absent') 'Slider unexpectedly saved a preset'
    Click 234
    Assert ([G321Dialog]::IsWindowVisible((Control 213)) -and ![G321Dialog]::IsWindowVisible((Control 241))) 'Advanced view failed'
    Test-ButtonGrid
    Assert ((Label 214) -eq '2400' -and (Label 215) -eq '1.5') 'Advanced view lost the chosen band'
    Click 234
    Click 233
    Assert ((Count-Bands) -eq 0 -and (Label 265) -eq '0 dB') 'Flat preset restore lost neutrality'
    foreach($name in @('Bass Boost','Talking','Gaming')){
        Choose-Preset $name
        Assert ((Count-Bands) -eq 5) "Expected five filters: $name"
        Assert (![G321Dialog]::IsWindowVisible((Control 246))) 'An imported band set was replaced'
        if($disconnected){
            Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'Applied a preset with no device'
            Assert ((Label 224) -like '*편집기에*' -or (Label 232) -like '*확인 불가*') 'Offline status missing'
        }
        # BM_GETCHECK on the automatic preamp checkbox.
        Assert ([G321Dialog]::SendMessage((Control 206),240,[intptr]0,[intptr]0).ToInt32() -eq 1) "Expected automatic preamp: $name"
    }
    Choose-Preset 'Default'
    Assert ((Count-Bands) -eq 0) 'Default preset should not add EQ filters'
    $fixture=(Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $fixtureDir 'Presence + Treble.json') | ConvertFrom-Json)
    $fixture.bands[0].hz=444
    $fixture | ConvertTo-Json -Depth 10 | Set-Content -Encoding UTF8 -LiteralPath (Join-Path $fixtureDir 'offline-smoke.json')
    Click 228
    Assert ((Label 224) -like '*파일 프리셋*' -and (Label 231) -like '*Default*') 'Rescan caused a preset load'
    Assert ((Db-Stamp) -eq 'absent') 'Rescan changed the PC database'
    Choose-Preset 'offline-smoke'
    Assert ((Label 214) -eq '444') 'New JSON was not loaded after rescanning'
    Choose-Preset 'Presence + Treble'
    Assert ((Label 231) -like '*Presence + Treble*') 'Active preset name missing'
    Assert ((Db-Stamp) -eq 'absent') 'Loading a preset wrote the PC database'
    Assert ((Label 251) -eq '250 Hz' -and (Label 255) -eq '8 kHz') 'Legacy frequency labels changed'
    Slide 241 19
    Assert ((Label 215) -eq '2.5' -and (Label 216) -eq '0.9' -and (Count-Bands) -eq 5) 'Slider replaced an existing parametric curve'
    Click 233
    Click 234
    Assert ((Label 213) -eq '피크 (Peak)') 'Filter type label mismatches engine'
    $curve=Read-Graph 'curve'
    Edit 215 '9'
    # Change Peak -> LowPass -> Peak without waiting for the preview timer.
    foreach($kind in @(3,0)){
        [void][G321Dialog]::SendMessage((Control 213),0x14e,[intptr]$kind,[intptr]0)
        [void][G321Dialog]::SendMessage($h,273,[intptr]((1 -shl 16) -bor 213),(Control 213))
    }
    Assert ((Label 215) -eq '9') 'Filter type switch lost the pending gain'
    Wait-For { (Label 231) -like '*수정됨*' } 'dirty marker'
    Start-Sleep -Milliseconds 350
    $edited=Read-Graph 'live'
    Assert ($curve.Rows -gt 3 -and $edited.Rows -gt 3 -and $curve.Trace -ne $edited.Trace) 'No live EQ curve change'
    Assert ((Db-Stamp) -eq 'absent') 'Live preview wrote the PC database'
    Click 233
    $restored=Read-Graph 'restored'
    $gain=Label 215
    $state=Label 231
    $sameCurve=$curve.Trace -eq $restored.Trace
    $diagnostic="gain=$gain, state=$state, exactTrace=$sameCurve, rows=$($curve.Rows)/$($edited.Rows)/$($restored.Rows), capture=$temp"
    Assert ($gain -eq '-3' -and $state -notlike '*수정됨*' -and $state -like '*Presence + Treble*') "Original preset not restored: $diagnostic"
    Assert ($restored.Trace -ne $edited.Trace -and [Math]::Abs($curve.Rows-$restored.Rows) -le 1) "Original EQ graph not restored: $diagnostic"
    Edit 214 '100000'
    Start-Sleep -Milliseconds 350
    Click 208
    Assert ((Db-Stamp) -eq 'absent') 'Invalid input persisted'
    Edit 214 '330'
    Start-Sleep -Milliseconds 350
    Click 208
    $saved=Db-Stamp
    Assert ($saved -ne 'absent' -and (Label 232) -like '*이 PC: 저장됨*') 'PC save state missing'
    Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'PC save enabled output without APO'
    Click 233
    Assert ((Label 214) -eq '250' -and (Db-Stamp) -eq $saved) 'Restore must use loaded preset, not last PC save'
    Edit 214 '330'
    Click 207
    $flat=Read-Graph 'bypass'
    Assert ($flat.Rows -gt 0 -and $flat.Rows -le 3) "Unexpected bypass curve rows: $($flat.Rows)"
    Assert ((Db-Stamp) -eq $saved) 'Bypass wrote the PC database'

    Edit 229 'GUI 시험'
    Click 219
    $named=Db-Stamp
    $db=Get-Content -Raw -Encoding UTF8 -LiteralPath $dbPath | ConvertFrom-Json
    Assert ($db[0].bypass -and $db[1].'GUI 시험'.bands[0].hz -eq 330) 'Named save mismatch'
    Edit 214 '555'
    Edit 229 'GUI 시험'
    Confirm-Click 219 $false
    Assert ((Db-Stamp) -eq $named) 'Declining duplicate save changed data'
    Edit 229 'GUI 복사'
    Click 219
    $db=Get-Content -Raw -Encoding UTF8 -LiteralPath $dbPath | ConvertFrom-Json
    Assert ($db[1].'GUI 시험'.bands[0].hz -eq 330 -and $db[1].'GUI 복사'.bands[0].hz -eq 555) 'Save as overwrote original'
    $saved=Db-Stamp
    Choose-Preset 'Default'
    Assert ((Count-Bands) -eq 0) 'Reset failed'
    Choose-Preset 'GUI 시험'
    Assert ((Count-Bands) -eq 5 -and (Label 214) -eq '330') 'Preset load failed'
    1..27 | ForEach-Object { Click 210 }
    Assert ((Count-Bands) -eq 32 -and ![G321Dialog]::IsWindowEnabled((Control 210))) '32 band limit failed'
    Click 234
    1..3 | ForEach-Object { if ([G321Dialog]::IsWindowEnabled((Control 236))) { Click 236 } }
    1..3 | ForEach-Object { Click 237 }
    Assert ((Label 235) -like '*31–32*' -and ![G321Dialog]::IsWindowVisible((Control 243))) 'Last slider page failed'
    Slide 242 19
    Assert ((Label 262) -eq '+2.5 dB') 'Last slider edit failed'
    Click 234
    Click 211
    Assert ((Count-Bands) -eq 31 -and (Db-Stamp) -eq $saved) 'Filter edits must stay in memory'
    Click 208
    Close-App
    Launch
    Assert ((Count-Bands) -eq 31) 'Restart state lost'
    $db=Get-Content -Raw -Encoding UTF8 -LiteralPath $dbPath | ConvertFrom-Json
    Assert ($db[0].bypass -and $db[1].'GUI 시험'.bands.Count -eq 5) 'PC save changed named preset'
    Choose-Preset 'GUI 시험'
    Confirm-Click 220 $true
    Wait-For { (Label 224) -eq '프리셋 삭제 완료' } 'delete custom preset'
    $db=Get-Content -Raw -Encoding UTF8 -LiteralPath $dbPath | ConvertFrom-Json
    Assert ($null -eq $db[1].'GUI 시험' -and $db[1].'GUI 복사'.bands[0].hz -eq 555) 'Unexpected deletion'
    Close-App

    # Exercise the pre-existing [current, named] format, not a new-format round trip.
    $legacy=New-Item -ItemType Directory -Path (Join-Path $temp 'legacy')
    $folder=New-Item -ItemType Directory -Path (Join-Path $legacy 'G321 Control')
    $legacyPath=Join-Path $folder 'presets.json'
    $empty=Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $fixtureDir 'Default.json') | ConvertFrom-Json
    $json=ConvertTo-Json -InputObject @($empty,@{'이전 설정'=$fixture}) -Depth 10
    [IO.File]::WriteAllText($legacyPath,$json,[Text.UTF8Encoding]::new($false))
    $stamp=Db-Stamp $legacyPath
    Launch $legacy.FullName
    Assert ((Count-Bands) -eq 0 -and (Label 232) -like '*이 PC: 저장됨*') 'Legacy current setting not loaded'
    Choose-Preset '이전 설정'
    Assert ((Label 214) -eq '444') 'Legacy named preset not loaded'
    Close-App
    Assert ((Db-Stamp $legacyPath) -eq $stamp) 'Legacy database was rewritten'
    foreach($name in $stock){
        $original=(Get-FileHash -LiteralPath (Join-Path $project ('preset/'+$name+'.json'))).Hash
        Assert ((Get-FileHash -LiteralPath (Join-Path $fixtureDir ($name+'.json'))).Hash -eq $original) "Changed stock file: $name"
    }
    "Graph pixel rows: EQ=$($curve.Rows) bypass=$($flat.Rows). Capture: $temp"
    "PASS | $battery | $status | graphic EQ, single list load, advanced, restore, explicit save, custom presets, restart, legacy"
}finally{
    # On assertion failure, clean up only our isolated test process without masking the error.
    if($app -and !$app.HasExited){$app.Kill();$app.WaitForExit()}
}
