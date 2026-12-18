# Read-only Linux cgroup v2 snapshot. No volume access or application requests.
param([string]$Container='trademe-scraper-motorwatch-1')
$ErrorActionPreference='Stop'
$probe=@'
set -eu
cd /sys/fs/cgroup
read -r current < memory.current
printf 'cgroup_bytes=%s\n' "$current"
while read -r key value; do
 case "$key" in
  anon|file|file_dirty|file_writeback|shmem|inactive_file|active_file|kernel)
   printf '%s_bytes=%s\n' "$key" "$value";;
 esac
done < memory.stat
found=0
browsers=0
for p in /proc/[0-9]*; do
 read -r name < "$p/comm" || continue
 case "$name" in
  chromium*|chrome*) browsers=$((browsers+1));;
  motors)
   found=1
   printf 'server_pid=%s\n' "${p##*/}"
   while read -r key value rest; do
    case "$key" in
     VmRSS:|VmHWM:|RssAnon:|RssFile:|RssShmem:) printf 'server_%s_KiB=%s\n' "${key%:}" "$value";;
     Threads:) printf 'server_threads=%s\n' "$value";;
    esac
   done < "$p/status";;
 esac
done
printf 'browser_processes=%s\n' "$browsers"
test "$found" = 1
'@
$raw=docker exec $Container sh -c ($probe.Replace("`r",""))
if($LASTEXITCODE){throw 'Motorwatch process or cgroup v2 metrics unavailable'}
$values=[ordered]@{time=(Get-Date).ToString('o')}
foreach($line in $raw){
 $key,$value=$line.Split('=')
 $values[$key]=[long]$value
}
[pscustomobject]$values
