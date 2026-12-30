param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release"
)
$ErrorActionPreference = "Stop"

$nativeDir = Resolve-Path "$PSScriptRoot\.."
$androidDir = Join-Path $nativeDir "android"
$distDir = Join-Path $nativeDir "dist"

$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

if (-not $env:ANDROID_HOME) {
    $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
}
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:ANDROID_PLATFORM = "android-35"
$env:ANDROID_JAR = "$env:ANDROID_HOME\platforms\android-35\android.jar"
if (-not $env:ANDROID_NDK_HOME) {
    $ndk = Get-ChildItem "$env:ANDROID_HOME\ndk" -Directory -ErrorAction SilentlyContinue | Sort-Object Name -Descending | Select-Object -First 1
    if ($ndk) { $env:ANDROID_NDK_HOME = $ndk.FullName }
}
if (-not $env:JAVA_HOME) {
    $javaExe = Get-ChildItem "$env:LOCALAPPDATA\Android\jdk-21" -Filter "java.exe" -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($javaExe) { $env:JAVA_HOME = $javaExe.Directory.Parent.FullName }
}

if (-not (Test-Path "$env:ANDROID_NDK_HOME")) { throw "Android NDK not found at $env:ANDROID_NDK_HOME" }
if (-not (Test-Path "$env:JAVA_HOME\bin\java.exe")) { throw "JDK 21 not found at $env:JAVA_HOME" }

$env:PATH = "$env:JAVA_HOME\bin;$env:PATH"

Write-Host "Using NDK: $env:ANDROID_NDK_HOME" -ForegroundColor Cyan
Write-Host "Building libicyteru_native.so (arm64-v8a, $Profile)..." -ForegroundColor Cyan
Push-Location $nativeDir
try {
    $ErrorActionPreference = "Continue"
    $ndkArgs = @("ndk", "--platform", "26", "-t", "arm64-v8a", "-o", "android/app/src/main/jniLibs", "build", "--lib")
    if ($Profile -eq "release") { $ndkArgs += "--release" }
    & cargo @ndkArgs
    if ($LASTEXITCODE -ne 0) { throw "cargo ndk failed with exit code $LASTEXITCODE" }
    if ($Profile -eq "release") {
        $strip = Join-Path $env:ANDROID_NDK_HOME "toolchains\llvm\prebuilt\windows-x86_64\bin\llvm-strip.exe"
        $so = Join-Path $nativeDir "android\app\src\main\jniLibs\arm64-v8a\libicyteru_native.so"
        if ((Test-Path $strip) -and (Test-Path $so)) {
            Write-Host "Stripping debug symbols from libicyteru_native.so..." -ForegroundColor Cyan
            & $strip --strip-debug $so
            if ($LASTEXITCODE -ne 0) { throw "llvm-strip failed with exit code $LASTEXITCODE" }
        }
    }
    $clang = Join-Path $env:ANDROID_NDK_HOME "toolchains\llvm\prebuilt\windows-x86_64\bin\clang.exe"
    & $clang --target=aarch64-linux-android26 -O2 -s -fPIE -pie "-Wl,-z,max-page-size=16384" android/host.c -ldl -o android/app/src/main/jniLibs/arm64-v8a/libicyteru_host.so
    if ($LASTEXITCODE -ne 0) { throw "building the artifact host failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

Write-Host "Packaging Android APK with Gradle..." -ForegroundColor Cyan
$sdkEscaped = $env:ANDROID_HOME -replace '\\', '\\'
"sdk.dir=$sdkEscaped" | Set-Content "$androidDir\local.properties" -Encoding ASCII

Push-Location $androidDir
try {
    $ErrorActionPreference = "Continue"
    .\gradlew.bat assembleDebug --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Gradle assembleDebug failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force $distDir | Out-Null
$apk = Join-Path $androidDir "app\build\outputs\apk\debug\app-debug.apk"
$outApk = Join-Path $distDir "icyteru-native-android.apk"
Copy-Item $apk $outApk -Force
Write-Host "Done! APK ready at: $outApk" -ForegroundColor Green
