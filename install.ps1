# 刻律 Lithica `lith` CLI 一键安装脚本（Windows PowerShell）
# 默认优先从国内直连镜像（https://lithica.kawaro.space/lith）下载，失败自动回退 GitHub Releases（KawaroX/lith）。

$ErrorActionPreference = "Stop"

$MirrorUrl = if ($env:LITH_MIRROR_URL) { $env:LITH_MIRROR_URL.TrimEnd("/") } else { "https://lithica.kawaro.space/lith" }
$Repo = if ($env:LITH_REPO) { $env:LITH_REPO } else { "KawaroX/lith" }
$Source = if ($env:LITH_SOURCE) { $env:LITH_SOURCE } else { "auto" }
$Version = if ($env:LITH_VERSION) { $env:LITH_VERSION } else { "latest" }
$InstallDir = if ($env:LITH_INSTALL_DIR) { $env:LITH_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "lith" }

$Target = "x86_64-pc-windows-msvc"
$Archive = "lith-$Target.zip"
$GhBase = if ($Version -eq "latest") {
    "https://github.com/$Repo/releases/latest/download"
} else {
    "https://github.com/$Repo/releases/download/$Version"
}

$Urls = @()
if ($Source -eq "github") {
    $Urls = @($GhBase)
} elseif ($Source -eq "mirror") {
    $Urls = @($MirrorUrl)
} else {
    if ($Version -eq "latest") {
        $Urls = @($MirrorUrl, $GhBase)
    } else {
        $Urls = @($GhBase, $MirrorUrl)
    }
}

$TmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("lith-install-" + [System.Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $TmpDir | Out-Null

try {
    $ZipPath = Join-Path $TmpDir $Archive

    $Downloaded = $false
    foreach ($BaseUrl in $Urls) {
        Write-Host "正在下载 $BaseUrl/$Archive ..."
        try {
            Invoke-WebRequest -Uri "$BaseUrl/$Archive" -OutFile $ZipPath
            $Downloaded = $true
            break
        } catch {
            Write-Warning "从 $BaseUrl 下载失败，尝试备用源..."
        }
    }

    if (-not $Downloaded) {
        throw "下载失败，请检查网络或稍后重试。"
    }

    New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    Expand-Archive -Path $ZipPath -DestinationPath $TmpDir -Force
    Copy-Item -Path (Join-Path $TmpDir "lith.exe") -Destination (Join-Path $InstallDir "lith.exe") -Force

    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (-not ($UserPath -split ";" | Where-Object { $_ -eq $InstallDir })) {
        $NewPath = if ($UserPath) { "$UserPath;$InstallDir" } else { $InstallDir }
        [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
        Write-Host "已将 $InstallDir 加入用户 PATH（重新打开终端后生效）。"
    }

    Write-Host "安装完成：$(Join-Path $InstallDir 'lith.exe')"
    Write-Host "运行 `lith auth status`（北航/北师大校园网免登录；校外运行 `lith auth login`）开始使用。"
} finally {
    Remove-Item -Recurse -Force $TmpDir -ErrorAction SilentlyContinue
}
