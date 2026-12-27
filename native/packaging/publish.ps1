# Sign the installer and put it where the app looks for updates (src/update.rs).
$ErrorActionPreference = 'Stop'
function Need($what) { if ($LASTEXITCODE) { throw "$what failed." } }

$version = $env:ICYTERU_NATIVE_VERSION
$name = "icyteru-native-setup-$version.exe"
npx --yes '@tauri-apps/cli@2' signer sign "dist/$name" | Out-Null
Need 'Signing'

$release = 'native'
gh release view $release *> $null
if ($LASTEXITCODE) {
  $notes = 'Test builds of Icyteru Native, the experimental client without a webview. It installs beside Icyteru and updates itself from here.'
  gh release create $release --prerelease --latest=false --target $env:GITHUB_SHA --title 'Icyteru Native (test builds)' --notes $notes
  Need 'Creating the release'
}
gh release upload $release "dist/$name" --clobber
Need 'Uploading the installer'

# Last, so it never points to something that is not there yet.
$feed = @{
  version   = $version
  url       = "https://github.com/$env:GITHUB_REPOSITORY/releases/download/$release/$name"
  signature = (Get-Content -Raw "dist/$name.sig").Trim()
}
[IO.File]::WriteAllText("$PWD/native.json", ($feed | ConvertTo-Json))
gh release upload $release native.json --clobber
Need 'Uploading the feed'

# The one before stays for whoever is downloading it right now.
$old = (gh release view $release --json assets | ConvertFrom-Json).assets |
  Where-Object name -like 'icyteru-native-setup-*.exe' | Sort-Object { [version]($_.name -replace '^icyteru-native-setup-|\.exe$') } -Descending |
  Select-Object -Skip 2
foreach ($asset in $old) { gh release delete-asset $release $asset.name --yes }
