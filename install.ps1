<#
  Installs clippy from its latest GitHub release:

      irm https://raw.githubusercontent.com/tutlouise/clippy/main/install.ps1 | iex

  It downloads the release zip, checks its SHA-256 against the release's checksum file, unpacks
  it to a temporary folder and runs `clippy.exe install`. That copies the program to
  %LOCALAPPDATA%\Clippy\bin, registers the MCP server with Claude Code and Codex where they are
  installed, writes a skill file for the agent and adds clippy to your Path.
  `clippy uninstall` takes all of it back out.

  Options, set before the line above:
      $env:CLIPPY_VERSION = 'v0.1.0'          a release other than the latest
      $env:CLIPPY_INSTALL_ARGS = '--no-path'  arguments for `clippy install` (see `clippy help`)
#>
& {
    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'
    [Net.ServicePointManager]::SecurityProtocol =
        [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

    $repo = 'tutlouise/clippy'
    $target = 'x86_64-pc-windows-msvc'
    if (-not [Environment]::Is64BitOperatingSystem) { throw 'clippy needs 64-bit Windows.' }

    $api = "https://api.github.com/repos/$repo/releases/latest"
    if ($env:CLIPPY_VERSION) { $api = "https://api.github.com/repos/$repo/releases/tags/$($env:CLIPPY_VERSION)" }
    $release = Invoke-RestMethod -Uri $api -Headers @{ 'User-Agent' = 'clippy-install' }
    $zip = $release.assets | Where-Object { $_.name -like "clippy-*-$target.zip" } | Select-Object -First 1
    if (-not $zip) { throw "Release $($release.tag_name) has no zip for $target." }
    $sum = $release.assets | Where-Object { $_.name -eq "$($zip.name).sha256" } | Select-Object -First 1
    if (-not $sum) { throw "Release $($release.tag_name) has no checksum for $($zip.name)." }

    $work = Join-Path ([IO.Path]::GetTempPath()) ('clippy-install-' + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $work | Out-Null
    try {
        $zipFile = Join-Path $work $zip.name
        $sumFile = Join-Path $work $sum.name
        Write-Host "Downloading clippy $($release.tag_name)"
        Invoke-WebRequest -Uri $zip.browser_download_url -OutFile $zipFile -UseBasicParsing
        Invoke-WebRequest -Uri $sum.browser_download_url -OutFile $sumFile -UseBasicParsing

        $want = (((Get-Content -Path $sumFile -Raw).Trim()) -split '\s+')[0].ToLower()
        # (.NET, not Get-FileHash / Expand-Archive: those are missing in some PowerShell setups)
        $sha = [Security.Cryptography.SHA256]::Create()
        $stream = [IO.File]::OpenRead($zipFile)
        try { $have = -join ($sha.ComputeHash($stream) | ForEach-Object { $_.ToString('x2') }) }
        finally { $stream.Dispose(); $sha.Dispose() }
        if ($want -ne $have) { throw "Checksum mismatch for $($zip.name): expected $want, got $have." }

        $unpacked = Join-Path $work 'clippy'
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zipFile, $unpacked)
        $exe = Join-Path $unpacked 'clippy.exe'
        if (-not (Test-Path $exe)) { throw "$($zip.name) holds no clippy.exe." }

        $more = @()
        if ($env:CLIPPY_INSTALL_ARGS) { $more = @($env:CLIPPY_INSTALL_ARGS -split '\s+' | Where-Object { $_ }) }
        & $exe install @more
        if ($LASTEXITCODE -ne 0) { throw "clippy install failed (exit $LASTEXITCODE)." }
    }
    finally {
        Remove-Item -Path $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
