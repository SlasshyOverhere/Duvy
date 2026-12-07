# Renders every app scene headlessly to target\snaps.
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
New-Item -ItemType Directory -Force target\snaps | Out-Null

$scenes = @("home", "search", "library", "watched", "settings", "settings-addons", "details", "person", "onboarding", "player")
foreach ($scene in $scenes) {
    cargo run -q -p duvy-app -- --snap "target\snaps\$scene.png" --scene $scene
    if ($LASTEXITCODE -ne 0) { throw "scene $scene failed" }
}
Write-Output ("rendered " + $scenes.Count + " scenes to target\snaps")
