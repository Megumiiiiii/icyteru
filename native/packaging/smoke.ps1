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
  $app = if ($mode -eq 'gpu') { Start-Process $exe -ArgumentList '--gpu' -PassThru } else { Start-Process $exe -PassThru }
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
  Stop-Process $app
}
$calls = (Invoke-WebRequest -UseBasicParsing http://127.0.0.1:9231/log).Content
Stop-Process $mock
if ($calls -notmatch 'session.list') { throw "The app never signed in: $calls" }
