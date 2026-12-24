$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Console]::OutputEncoding = [Text.Encoding]::UTF8

# Only the addresses assigned by Config::generate identify our tunnel.
# Never reset DNS on the physical uplink or remove unrelated default routes.
$addresses = @(Get-NetIPAddress | Where-Object { $_.InterfaceAlias -eq 'RustBox' })
if ($addresses.Count) {
    $tunnel = @($addresses | Where-Object {
        $_.IPAddress -in '172.19.0.1', 'fdfe:dcba:9876::1'
    } | Select-Object -ExpandProperty InterfaceIndex -Unique)
    if ($tunnel.Count -ne 1) { throw 'Cannot identify the RustBox tunnel' }
    $index = $tunnel[0]
    Set-DnsClientServerAddress -InterfaceIndex $index -ResetServerAddresses
    $routes = Get-NetRoute -PolicyStore ActiveStore | Where-Object {
        $_.InterfaceIndex -eq $index -and $_.InterfaceAlias -eq 'RustBox' -and $_.Protocol -eq 'NetMgmt'
    }
    foreach ($route in $routes) {
        Remove-NetRoute -InputObject $route -Confirm:$false
    }
}
Clear-DnsClientCache
