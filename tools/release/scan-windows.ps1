# 发布前扫描真实应用与两种安装器；不修改 Defender 配置，也不自动恢复隔离文件。
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$ReleaseDirectory
)

$ErrorActionPreference = 'Stop'
$release = (Resolve-Path -LiteralPath $ReleaseDirectory).Path
$status = Get-MpComputerStatus
if (-not $status.AntivirusEnabled -or -not $status.AMServiceEnabled) {
    throw 'Defender 不可用，不能把未扫描产物作为扫描通过发布。'
}
$scanner = Join-Path $env:ProgramFiles 'Windows Defender/MpCmdRun.exe'
if (-not (Test-Path -LiteralPath $scanner -PathType Leaf)) {
    throw '找不到 Defender 命令行扫描器。'
}

# runner 上的 RPC 失败可能是暂时的；重试后改用 Defender 自带的更新客户端。
$signatureUpdated = $false
foreach ($delay in @(0, 5, 15)) {
    if ($delay -gt 0) {
        Start-Sleep -Seconds $delay
    }
    try {
        Update-MpSignature -ErrorAction Stop
        $signatureUpdated = $true
        break
    } catch {
        Write-Warning "Defender 病毒库更新失败：$($_.Exception.Message)"
    }
}
if (-not $signatureUpdated) {
    Write-Warning '改用 MpCmdRun 直接从微软更新 Defender 病毒库。'
    & $scanner -SignatureUpdate -MMPC
    if ($LASTEXITCODE -ne 0) {
        throw "Defender 病毒库更新失败：MpCmdRun 退出码 $LASTEXITCODE，停止发布。"
    }
}
$status = Get-MpComputerStatus
if (-not $status.AntivirusEnabled -or -not $status.AMServiceEnabled -or
    [string]::IsNullOrWhiteSpace($status.AntivirusSignatureVersion)) {
    throw '更新后 Defender 不可用或没有可验证的病毒库版本，停止发布。'
}
Write-Host "Defender 引擎：$($status.AMEngineVersion)，病毒库：$($status.AntivirusSignatureVersion)"

$app = Join-Path $release 'toiler-desktop.exe'
$nsis = @(Get-ChildItem -Path (Join-Path $release 'bundle/nsis/*.exe') -File)
$msi = @(Get-ChildItem -Path (Join-Path $release 'bundle/msi/*.msi') -File)
if (-not (Test-Path -LiteralPath $app -PathType Leaf) -or $nsis.Count -eq 0 -or $msi.Count -eq 0) {
    throw '应用或安装包缺失（也可能已被实时防护隔离），停止发布。'
}
$files = @($app) + @($nsis.FullName) + @($msi.FullName)
foreach ($file in $files) {
    Write-Host "扫描：$file"
    # 禁止自动修复，仅报告扫描结果；实时防护仍保持原状。
    & $scanner -Scan -ScanType 3 -File $file -DisableRemediation
    if ($LASTEXITCODE -ne 0) {
        throw "Defender 扫描未通过：$file，退出码 $LASTEXITCODE；请检查扫描输出并向微软提交样本。"
    }
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "扫描后文件缺失：$file，停止发布。"
    }
    Get-FileHash -LiteralPath $file -Algorithm SHA256 | Format-List
}
