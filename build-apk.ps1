param(
    [ValidateSet("debug", "release")]
    [string]$Mode = "debug"
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $Root

# Pastikan Cargo ada di PATH
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
if (Test-Path $CargoBin) {
    $env:PATH = "$CargoBin;$env:PATH"
}

# Pastikan JAVA_HOME memakai JDK 17/21 (bukan JDK 8)
if (-not $env:JAVA_HOME -or $env:JAVA_HOME -match "jdk1\.8") {
    $JdkCandidates = @(
        "C:\Program Files\Eclipse Adoptium\jdk-21.0.6.7-hotspot",
        "C:\Program Files\Android\Android Studio\jbr"
    )
    $FoundJdk = $JdkCandidates | Where-Object { Test-Path (Join-Path $_ "bin\java.exe") } | Select-Object -First 1
    if (-not $FoundJdk) {
        $FoundJdk = Get-ChildItem "C:\Program Files\Eclipse Adoptium", "C:\Program Files\Java" -Directory -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match "jdk-(17|21|22|23)" -and (Test-Path (Join-Path $_.FullName "bin\java.exe")) } |
            Sort-Object Name -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if ($FoundJdk) {
        $env:JAVA_HOME = $FoundJdk
        $env:PATH = "$env:JAVA_HOME\bin;$env:PATH"
    }
}

Write-Host "==> Mengecek toolchain..." -ForegroundColor Cyan
Write-Host "    JAVA_HOME : $env:JAVA_HOME"

foreach ($cmd in @("rustup", "cargo")) {
    if (-not (Get-Command $cmd -ErrorAction SilentlyContinue)) {
        throw "Tool '$cmd' tidak ditemukan. Install Rust lewat https://rustup.rs"
    }
}

if (-not (Get-Command "cargo-ndk" -ErrorAction SilentlyContinue)) {
    Write-Host "cargo-ndk belum ada, memasang lewat cargo install cargo-ndk --locked..." -ForegroundColor Yellow
    cargo install cargo-ndk --locked
    if ($LASTEXITCODE -ne 0) { throw "Gagal memasang cargo-ndk" }
}

$SdkPath = $env:ANDROID_HOME
if (-not $SdkPath) { $SdkPath = $env:ANDROID_SDK_ROOT }
if (-not $SdkPath) {
    $Candidate = Join-Path $env:LOCALAPPDATA "Android\Sdk"
    if (Test-Path $Candidate) { $SdkPath = $Candidate }
}
if (-not $SdkPath -or -not (Test-Path $SdkPath)) {
    throw "ANDROID_HOME / ANDROID_SDK_ROOT tidak ditemukan. Pasang Android SDK & NDK atau gunakan workflow GitHub Actions (.github/workflows/build-apk.yml)."
}
$env:ANDROID_HOME = $SdkPath
$env:ANDROID_SDK_ROOT = $SdkPath

if (-not $env:ANDROID_NDK_HOME) {
    $NdkDir = Join-Path $SdkPath "ndk"
    if (Test-Path $NdkDir) {
        $PreferredNdk = Get-ChildItem $NdkDir -Directory |
            Where-Object { $_.Name -like "26.3.*" } |
            Select-Object -First 1
        if (-not $PreferredNdk) {
            $PreferredNdk = Get-ChildItem $NdkDir -Directory |
                Where-Object { $_.Name -like "27.*" } |
                Sort-Object Name -Descending |
                Select-Object -First 1
        }
        if (-not $PreferredNdk) {
            $PreferredNdk = Get-ChildItem $NdkDir -Directory |
                Sort-Object Name -Descending |
                Select-Object -First 1
        }
        if ($PreferredNdk) {
            $env:ANDROID_NDK_HOME = $PreferredNdk.FullName
        }
    }
}
if (-not $env:ANDROID_NDK_HOME) {
    throw "Android NDK belum terpasang di '$SdkPath\ndk'. Pasang lewat Android Studio SDK Manager -> SDK Tools -> NDK (Side by side)."
}

Write-Host "    SDK       : $env:ANDROID_HOME"
Write-Host "    NDK       : $env:ANDROID_NDK_HOME"

Write-Host "==> Memastikan target Android Rust terpasang..." -ForegroundColor Cyan
rustup target add aarch64-linux-android armv7-linux-androideabi
if ($LASTEXITCODE -ne 0) { throw "Gagal memasang target Android Rust" }

$JniOut = Join-Path $Root "android\app\src\main\jniLibs"
Write-Host "==> Build library Rust (libkatube_core.so)..." -ForegroundColor Cyan
cargo ndk -t arm64-v8a -t armeabi-v7a -o $JniOut build --release -p katube-android
if ($LASTEXITCODE -ne 0) { throw "Build cargo-ndk gagal" }

# Cari Gradle 8.7+
$GradleCmd = $null
$GradleCandidates = @(
    (Join-Path $Root "android\gradlew.bat"),
    (Join-Path $Root ".tools\gradle-8.9\bin\gradle.bat")
)
foreach ($cand in $GradleCandidates) {
    if (Test-Path $cand) {
        $GradleCmd = $cand
        break
    }
}
if (-not $GradleCmd) {
    $CmdOnPath = Get-Command "gradle" -ErrorAction SilentlyContinue
    if ($CmdOnPath) { $GradleCmd = $CmdOnPath.Source }
}
if (-not $GradleCmd) {
    $DistRoot = Join-Path $env:USERPROFILE ".gradle\wrapper\dists"
    if (Test-Path $DistRoot) {
        $Cached = Get-ChildItem $DistRoot -Recurse -Filter "gradle.bat" -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match "gradle-8\.([7-9]|[1-9][0-9])" } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($Cached) { $GradleCmd = $Cached.FullName }
    }
}
if (-not $GradleCmd) {
    throw "Gradle 8.7+ tidak ditemukan di android\gradlew.bat, .tools\gradle-8.9, PATH, maupun cache wrapper."
}
Write-Host "    GRADLE    : $GradleCmd"

$Task = if ($Mode -eq "release") { "assembleRelease" } else { "assembleDebug" }
Write-Host "==> Build APK Android ($Task)..." -ForegroundColor Cyan
Push-Location (Join-Path $Root "android")
try {
    & $GradleCmd $Task --no-daemon
    if ($LASTEXITCODE -ne 0) { throw "Build Gradle gagal" }
} finally {
    Pop-Location
}

$ApkDir = Join-Path $Root "android\app\build\outputs\apk\$Mode"
Write-Host "`nSelesai! Cek hasil APK di: $ApkDir" -ForegroundColor Green
Get-ChildItem $ApkDir -Filter "*.apk" -ErrorAction SilentlyContinue | Select-Object Name, Length, FullName
