# Install, start against the mock gateway, and record memory plus a screenshot.
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force dist, smoke-home | Out-Null
$setup = Get-ChildItem dist/icyteru-native-setup-*.exe | Select-Object -First 1
Start-Process $setup.FullName -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
$exe = "$env:LOCALAPPDATA\Programs\Icyteru Native\icyteru-native.exe"
if (-not (Test-Path $exe)) { throw 'The installer did not install the app.' }

$env:ICYTERU_NATIVE_HOME = (Resolve-Path smoke-home).Path
[IO.File]::WriteAllText("$env:ICYTERU_NATIVE_HOME\credentials.json", '{"url":"http://127.0.0.1:9231","username":"demo","password":"smoke"}')
$mock = Start-Process python -ArgumentList 'tests/mock_gateway.py', '9231' -PassThru
Start-Sleep 4

Add-Type -AssemblyName System.Windows.Forms, System.Drawing
foreach ($mode in 'cpu', 'gpu') {
  $app = if ($mode -eq 'gpu') { Start-Process $exe -ArgumentList '--gpu' -PassThru } else { Start-Process $exe -RedirectStandardError dist/app.log -PassThru }
  Start-Sleep 10
  $app.Refresh()
  if ($app.HasExited) {
    # Hosted runners have no GPU driver; only the default mode must work there.
    if ($mode -eq 'cpu') { throw "The app exited with $($app.ExitCode)." }
    "$mode`: did not start on this runner" | Tee-Object -Append dist/memory.txt
    continue
  }
  $private = (Get-CimInstance Win32_PerfFormattedData_PerfProc_Process -Filter "IDProcess=$($app.Id)").WorkingSetPrivate
  "{0}: private working set {1:N1} MB (the Task Manager number), window '{2}'" -f $mode, ($private / 1MB), $app.MainWindowTitle | Tee-Object -Append dist/memory.txt
  $area = [Windows.Forms.SystemInformation]::VirtualScreen
  $bitmap = New-Object Drawing.Bitmap $area.Width, $area.Height
  [Drawing.Graphics]::FromImage($bitmap).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
  $bitmap.Save("$PWD\dist\screen-$mode.png")
  if ($mode -eq 'cpu') {
    # A second start hands over and leaves.
    $second = Start-Process $exe -PassThru
    if (-not $second.WaitForExit(15000)) { throw 'A second instance stayed.' }
    if (@(Get-Process icyteru-native).Count -ne 1) { throw 'There is not exactly one instance.' }

    $open = (Get-Item 'HKCU:\Software\Classes\icyteru-native\shell\open\command').GetValue('')
    if ($open -ne "`"$exe`" `"%1`"") { throw "The link opens: $open" }

    $news = '[["short","reply","A reply for the notification"]]'
    Invoke-WebRequest -UseBasicParsing -Method Post -Headers @{ Cookie = 'hermes_session_at=smoke' } -ContentType 'application/json' -Body $news http://127.0.0.1:9231/happen | Out-Null
    Start-Sleep 8
    $toast = Get-Content dist/app.log | Select-String '^toast'
    if (-not $toast) { throw "No notification was sent: $(Get-Content -Raw dist/app.log)" }
    "notification: $toast" | Tee-Object -Append dist/memory.txt
    $screen = New-Object Drawing.Bitmap $area.Width, $area.Height
    [Drawing.Graphics]::FromImage($screen).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
    $screen.Save("$PWD\dist\screen-toast.png")

    # The link of a notification opens its chat in the running instance.
    Start-Process 'icyteru-native://open?session=short&profile=default'
    Start-Sleep 5
    if (@(Get-Process icyteru-native).Count -ne 1) { throw 'The link did not reach the running instance.' }
    $log = (Invoke-WebRequest -UseBasicParsing http://127.0.0.1:9231/log).Content
    if ($log -notmatch 'session.resume') { throw "The link did not open the chat: $log" }
  }
  Stop-Process $app
}
# Only an app that broke by itself may say that it crashed.
$logs = "$env:ICYTERU_NATIVE_HOME\logs"
if ((Test-Path "$logs\crash.txt") -or (Test-Path "$logs\last-crash.txt")) { throw "Being killed counted as a crash: $(Get-Content -Raw $logs\*crash.txt)" }
$app = Start-Process $exe -PassThru
Start-Sleep 6
$app.Refresh()
if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(15000)) { throw 'The app did not close.' }
if (Test-Path "$logs\crash.txt") { throw 'Being closed counted as a crash.' }
# An update over the running app, the way the app starts it.
$app = Start-Process $exe -PassThru
Start-Sleep 5
# Not with -Wait: that also waits for the app which the installer starts again.
$update = Start-Process $setup.FullName -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/SP-', '/relaunch=1' -PassThru
if (-not $update.WaitForExit(120000)) { throw 'The update did not finish.' }
Start-Sleep 6
$running = @(Get-Process icyteru-native -ErrorAction SilentlyContinue)
if ($running.Count -ne 1) { throw "After the update $($running.Count) instances run." }
Stop-Process $running
if ((Test-Path "$logs\crash.txt") -or (Test-Path "$logs\last-crash.txt")) { throw 'An update counted as a crash.' }
# A diagram is drawn by a second process of the app, over its pipes.
$start = [Diagnostics.ProcessStartInfo]::new($exe, '--draw-diagram')
$start.RedirectStandardInput = $start.RedirectStandardOutput = $true
$start.UseShellExecute = $false
$drawing = [Diagnostics.Process]::Start($start)
$drawing.StandardInput.Write('{"source":"flowchart TD\nA[Satu] --> B[Dua]","ink":"#ffffff","muted":"#999999","line":"#999999","accent":"#c79bff","card":"#1f1830"}')
$drawing.StandardInput.Close()
$svg = $drawing.StandardOutput.ReadToEnd()
if (-not $drawing.WaitForExit(15000) -or $svg -notmatch 'Satu' -or $svg -notmatch '"Ok"') { throw "The diagram was not drawn: $svg" }
"diagram: $($svg.Length) characters" | Tee-Object -Append dist/memory.txt
# A program of a reply runs in a second process too, and sends its first picture.
$start = [Diagnostics.ProcessStartInfo]::new($exe, '--run-artifact')
$start.RedirectStandardInput = $start.RedirectStandardOutput = $true
$start.UseShellExecute = $false
$program = [Diagnostics.Process]::Start($start)
$program.StandardInput.WriteLine('{"source":"export component A inherits Window { background: Look.accent; Text { text: \"Satu\"; color: Look.ink; } }","look":{"background":"#14101f","ink":"#ffffff","muted":"#999999","line":"#999999","card":"#1f1830","accent":"#c79bff","accent_ink":"#000000","dark":true},"size":{"width":200,"height":100,"scale":1.0}}')
$program.StandardInput.Flush()
$bytes = [byte[]]::new(9 + 200 * 100 * 3)
$got = 0
while ($got -lt $bytes.Length -and ($more = $program.StandardOutput.BaseStream.Read($bytes, $got, $bytes.Length - $got)) -gt 0) { $got += $more }
$last = $bytes[($bytes.Length - 3)..($bytes.Length - 1)] -join ','
if ($got -ne $bytes.Length -or $bytes[0] -ne 80 -or $last -ne '199,155,255') { throw "The program did not run: $got bytes, $last" }
"program: $got bytes, $([Math]::Round($program.PrivateMemorySize64 / 1MB, 1)) MB" | Tee-Object -Append dist/memory.txt
$program.StandardInput.Close()
if (-not $program.WaitForExit(5000)) { throw 'The program outlived its panel.' }
# Hermes hands: the node connects, hides its token, and never outlives the app.
python -m pip install --quiet websockets Pillow uiautomation
[IO.File]::WriteAllText("$PWD\dist-relay.py", @'
import asyncio, json, websockets
async def serve(ws):
    hello = json.loads(await ws.recv())
    open("dist/hands.txt", "w").write(f"{hello['device']} {hello['token'] == 'smoke-token'}")
    await ws.send(json.dumps({"type": "welcome"}))
    async for _ in ws: pass
async def main():
    async with websockets.serve(serve, "127.0.0.1", 9377): await asyncio.sleep(120)
asyncio.run(main())
'@)
$relay = Start-Process python -ArgumentList 'dist-relay.py' -PassThru
[IO.File]::WriteAllText("$env:ICYTERU_NATIVE_HOME\relay.json", '{"url":"ws://127.0.0.1:9377","token":"smoke-token"}')
$kept = if (Test-Path "$env:ICYTERU_NATIVE_HOME\settings.json") { Get-Content -Raw "$env:ICYTERU_NATIVE_HOME\settings.json" | ConvertFrom-Json } else { [pscustomobject]@{} }
$kept | Add-Member -Force hands_auto $true
[IO.File]::WriteAllText("$env:ICYTERU_NATIVE_HOME\settings.json", ($kept | ConvertTo-Json -Depth 9))
function Nodes { @(Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -like '*hands_node.py*' }) }
$app = Start-Process $exe -PassThru
for ($i = 0; $i -lt 30 -and -not (Test-Path dist/hands.txt); $i++) { Start-Sleep 1 }
if (-not (Test-Path dist/hands.txt)) { throw 'Hermes hands never connected.' }
"hands: $(Get-Content dist/hands.txt)" | Tee-Object -Append dist/memory.txt
if ((Get-Content dist/hands.txt) -ne 'icyteru-native True') { throw 'Hermes hands said the wrong things.' }
if ((Nodes).Count -eq 0) { throw 'The node is not to be seen.' }
if ((Nodes).CommandLine -match 'smoke-token') { throw 'The token is in the process list.' }
Stop-Process $app -Force
Start-Sleep 3
if ((Nodes).Count -ne 0) { throw 'The node outlived the app.' }
Stop-Process $relay
$kept.hands_auto = $false
[IO.File]::WriteAllText("$env:ICYTERU_NATIVE_HOME\settings.json", ($kept | ConvertTo-Json -Depth 9))
foreach ($how in 'panic', 'thread', 'fault') {
  Remove-Item "$logs\*crash.txt" -ErrorAction SilentlyContinue
  $app = Start-Process $exe -ArgumentList "--break=$how" -PassThru
  if (-not $app.WaitForExit(30000)) { throw "The app survived: $how" }
  if (-not (Test-Path "$logs\crash.txt")) { throw "Nothing was written down: $how" }
  "crash ($how): " + ((Get-Content "$logs\crash.txt" | Select-Object -Skip 1) -join ' | ') | Tee-Object -Append dist/memory.txt
}
Get-Content "$logs\native.log" | Select-Object -Last 40 | Out-File dist/native.log

$calls = (Invoke-WebRequest -UseBasicParsing http://127.0.0.1:9231/log).Content
Stop-Process $mock
if ($calls -notmatch 'session.list') { throw "The app never signed in: $calls" }

# Nothing of it stays in the registry.
Start-Process "$env:LOCALAPPDATA\Programs\Icyteru Native\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
Start-Sleep 3
if (Test-Path 'HKCU:\Software\Classes\icyteru-native') { throw 'The uninstaller left the link behind.' }
