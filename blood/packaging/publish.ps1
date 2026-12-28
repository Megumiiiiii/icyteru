# Sign the installer and put it where the app looks for updates.
$ErrorActionPreference = 'Stop'
function Need($what) { if ($LASTEXITCODE) { throw "$what failed." } }

$version = $env:ICYTERU_BLOOD_VERSION
$name = "icyteru-blood-setup-$version.exe"
npx --yes '@tauri-apps/cli@2' signer sign "dist/$name" | Out-Null
Need 'Signing'

$release = 'blood'
gh release view $release *> $null
if ($LASTEXITCODE) {
  $notes = 'Test builds of Icyteru Blood, the experimental client written in Blood. It installs beside Icyteru and Icyteru Native and updates itself from here.'
  gh release create $release --prerelease --latest=false --target $env:GITHUB_SHA --title 'Icyteru Blood (test builds)' --notes $notes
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
[IO.File]::WriteAllText("$PWD/blood.json", ($feed | ConvertTo-Json))
gh release upload $release blood.json --clobber
Need 'Uploading the feed'

# The one before stays for whoever is downloading it right now.
$old = (gh release view $release --json assets | ConvertFrom-Json).assets |
  Where-Object name -like 'icyteru-blood-setup-*.exe' | Sort-Object { [version]($_.name -replace '^icyteru-blood-setup-|\.exe$') } -Descending |
  Select-Object -Skip 2
foreach ($asset in $old) { gh release delete-asset $release $asset.name --yes }
