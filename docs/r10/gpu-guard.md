# Windows 图形验证环境

## 口径与复跑

以下检查用于原生实窗和离屏参考测试。使用独立 PowerShell 会话，设置本轮新建的证据目录 `$d` 和显卡全名 `$env:EXA_R10_ADAPTER`。脚本中的驱动版本对应 Windows 参考机。每轮图形命令前后用不同标签执行 `Test-ExaGraphicsState`。若出现驱动重置、设备丢失、进程残留或桌面隔离异常，保留日志并停止该轮验证。全程只使用虚拟输入。

```powershell
$since=(Get-Item $d).CreationTime.AddMinutes(-1)
function Test-ExaGraphicsState($tag) {
    $v=Get-CimInstance Win32_VideoController
    $p=Get-Process | Where-Object ProcessName -Match '^exa($|-)|^cargo$|^rustc$|acceptance'
    $e=foreach($log in 'System','Application'){
        try {
            Get-WinEvent -FilterHashtable @{LogName=$log;StartTime=$since} -ErrorAction Stop |
                Where-Object {
                    $_.ProviderName -match 'Display|amdw|amdk|WHEA|DxgKrnl|Application Error|Application Hang|Windows Error Reporting' -or
                    $_.Id -eq 4101 -or $_.Message -match 'LiveKernelEvent|device lost|TDR failure|显示驱动程序'
                }
        } catch {
            if($_.FullyQualifiedErrorId -notlike 'NoMatchingEventsFound*'){throw}
        }
    }
    & {Get-Date -Format o; $v | Format-List Name,DriverVersion,Status,ConfigManagerErrorCode; $p; $e} > "$d/$tag.txt"
    if($p -or $e -or ($v | Where-Object {$_.Status -ne 'OK' -or $_.ConfigManagerErrorCode}) -or
       !($v | Where-Object {$_.Name -eq $env:EXA_R10_ADAPTER -and $_.DriverVersion -eq '32.0.31036.5004'})){
        throw "Check guard records for $tag"
    }
}
```
