# 大模型服务停止脚本（算力机上执行，路径填进驾驶舱「停止指令」）
# 只改下面这一行：与 start-llm.ps1 里的 --port 保持一致
$LlmPort = 8080

# 按监听端口找到进程并结束（比按进程名杀准，不会误杀）
$conns = Get-NetTCPConnection -LocalPort $LlmPort -State Listen -ErrorAction SilentlyContinue
if (-not $conns) { Write-Output "not running"; exit 0 }
foreach ($c in $conns) {
    Stop-Process -Id $c.OwningProcess -Force -ErrorAction SilentlyContinue
}
# 等端口释放（显存真正还回来）
$deadline = (Get-Date).AddSeconds(20)
while ((Get-Date) -lt $deadline -and (Get-NetTCPConnection -LocalPort $LlmPort -State Listen -ErrorAction SilentlyContinue)) {
    Start-Sleep -Milliseconds 500
}
Write-Output "stopped"
