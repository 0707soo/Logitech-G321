# Exercise the built Win32 dialog using an isolated per-run settings directory.
param([switch]$MeasureIdle)
$ErrorActionPreference='Stop'
$project=Split-Path $PSScriptRoot
$temp=New-Item -Type Directory -Path (Join-Path $project ('target/gui-test/'+[guid]::NewGuid().ToString('N')))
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
    [DllImport("user32")] public static extern bool PostMessage(IntPtr h,int m,IntPtr w,IntPtr l);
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
function Control([int]$id){[G321Dialog]::GetDlgItem($h,$id)}
function Label([int]$id){$s=[Text.StringBuilder]::new(512);[void][G321Dialog]::Read((Control $id),13,[intptr]512,$s);$s.ToString()}
function Edit([int]$id,[string]$s){[void][G321Dialog]::Write((Control $id),12,[intptr]0,$s)}
function Click([int]$id){[void][G321Dialog]::SendMessage((Control $id),245,[intptr]0,[intptr]0)}
function Count-Bands{[G321Dialog]::SendMessage((Control 209),326,[intptr]0,[intptr]0).ToInt32()}
function Assert($ok,$msg){if(!$ok){throw $msg}}
function Graph-Rows([string]$name){
    Add-Type -AssemblyName System.Drawing
    $rect=[G321Dialog+Rect]::new()
    [void][G321Dialog]::GetWindowRect($h,[ref]$rect)
    $bmp=[Drawing.Bitmap]::new(($rect.right-$rect.left),($rect.bottom-$rect.top),[Drawing.Imaging.PixelFormat]::Format24bppRgb)
    try{
        $g=[Drawing.Graphics]::FromImage($bmp)
        try{$dc=$g.GetHdc();try{Assert ([G321Dialog]::PrintWindow($h,$dc,2)) 'Window capture failed'}finally{$g.ReleaseHdc($dc)}}finally{$g.Dispose()}
        $bmp.Save((Join-Path $temp "$name.png"),[Drawing.Imaging.ImageFormat]::Png)
        $target=[Drawing.Color]::FromArgb(160,223,169).ToArgb()
        $rows=0
        for($y=0;$y -lt $bmp.Height;$y++){
            for($x=0;$x -lt $bmp.Width;$x+=4){
                if($bmp.GetPixel($x,$y).ToArgb() -eq $target){$rows++;break}
            }
        }
        return $rows
    }finally{$bmp.Dispose()}
}
function Launch {
    $start=[Diagnostics.ProcessStartInfo]::new()
    $start.FileName=Join-Path $project 'target/release/g321-control-gui.exe'
    $start.UseShellExecute=$false
    $start.WindowStyle='Normal'
    $start.EnvironmentVariables['LOCALAPPDATA']=$temp.FullName
    $script:app=[Diagnostics.Process]::Start($start)
    for($i=0;$i -lt 100;$i++){
        $script:h=[G321Dialog]::Window($app.Id)
        if($h -ne [intptr]0){return}
        Start-Sleep -Milliseconds 100
    }
    throw 'GUI not found'
}
function Close-App {
    if($app -and !$app.HasExited){
        [void][G321Dialog]::PostMessage($h,16,[intptr]0,[intptr]0)
        if(!$app.WaitForExit(5000)){$app.Kill();throw 'GUI did not exit normally'}
    }
}
try{
    Launch
    for($i=0;$i -lt 100 -and (Label 203) -like '*조회 중*';$i++){Start-Sleep -Milliseconds 100}
    $battery=Label 201
    $status=Label 203
    Assert ($status -like '*미등록*미적용*') "Expected unregistered G321, got $status"
    Assert (![G321Dialog]::IsWindowEnabled((Control 225))) 'Publish enabled without APO'
    Assert ((Count-Bands) -eq 5) 'Expected clarity preset'
    Assert ((Label 213) -eq '피크 (Peak)') 'Filter type label mismatches engine'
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
    $curve=Graph-Rows 'curve'
    Edit 214 '100000'
    Click 208
    Assert ((Label 224) -notlike '*저장했습니다*') 'Invalid input accepted'
    Edit 214 '330'
    Click 208
    Click 207
    $flat=Graph-Rows 'bypass'
    Assert ($flat -gt 0 -and $flat -le 3 -and $curve -gt $flat) "Unexpected painted curve: EQ $curve / bypass $flat"
    Edit 217 'GUI 시험'
    Click 219
    Click 223
    Assert ((Count-Bands) -eq 0) 'Reset failed'
    Click 218
    Assert ((Count-Bands) -eq 5 -and (Label 214) -eq '330') 'Preset load failed'
    1..5 | ForEach-Object { Click 210 }
    Assert ((Count-Bands) -eq 10 -and ![G321Dialog]::IsWindowEnabled((Control 210))) '10 band limit failed'
    Click 211
    Assert ((Count-Bands) -eq 9) 'Remove failed'
    Close-App
    Launch
    Assert ((Count-Bands) -eq 9) 'Restart state lost'
    $db=Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $temp 'G321 Control/presets.json') | ConvertFrom-Json
    Assert ($db[0].bypass -and $db[1].'GUI 시험'.bands[0].hz -eq 330) 'Saved JSON mismatch'
    [void][G321Dialog]::PostMessage((Control 220),245,[intptr]0,[intptr]0)
    for($i=0;$i -lt 50;$i++){$q=[G321Dialog]::Question($h);if($q -ne [intptr]0){break};Start-Sleep -Milliseconds 50}
    Assert ($q -ne [intptr]0) 'Delete confirmation missing'
    [void][G321Dialog]::SendMessage([G321Dialog]::GetDlgItem($q,6),245,[intptr]0,[intptr]0)
    for($i=0;$i -lt 50 -and (Label 224) -ne '프리셋 삭제 완료';$i++){Start-Sleep -Milliseconds 50}
    Assert ((Label 224) -eq '프리셋 삭제 완료') 'Preset deletion failed'
    "Graph pixel rows: EQ=$curve bypass=$flat. Capture: $temp"
    "PASS | $battery | $status | PEQ, Bypass, preset, restart"
}finally{Close-App}




