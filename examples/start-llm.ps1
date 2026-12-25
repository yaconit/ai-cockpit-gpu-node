# 大模型服务启动脚本（算力机上执行，路径填进驾驶舱「启动指令」）
# 只改下面这一行：换成主公平时手动起大模型的那条命令
$LlmCmd = 'llama-server -m D:\models\qwen3-14b-Q4_K_M.gguf --host 0.0.0.0 --port 8080 -ngl 99'

# 已在跑就不再起一遍
$port = if ($LlmCmd -match '--port\s+(\d+)') { [int]$Matches[1] } else { 0 }
if ($port -gt 0 -and (Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction SilentlyContinue)) {
    Write-Output "already listening on $port"
    exit 0
}
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = 'cmd.exe'
$psi.Arguments = "/C $LlmCmd"
$psi.UseShellExecute = $false
$psi.WindowStyle = 'Hidden'
[void][System.Diagnostics.Process]::Start($psi)
Write-Output "started"
