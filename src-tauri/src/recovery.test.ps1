# No networking modules are loaded. All network cmdlets are local test doubles.
$ErrorActionPreference = 'Stop'
Import-Module Microsoft.PowerShell.Utility
$PSModuleAutoLoadingPreference = 'None'
$calls = [Collections.Generic.List[string]]::new()
function Get-NetIPAddress { foreach ($address in $addressesForTest) { [pscustomobject]$address } }
function Set-DnsClientServerAddress([int]$InterfaceIndex, [switch]$ResetServerAddresses) {
    if (!$ResetServerAddresses) { throw 'Expected a reset' }
    $calls.Add('DNS ' + $InterfaceIndex)
}
function Get-NetRoute($PolicyStore) {
    if ($PolicyStore -ne 'ActiveStore') { throw 'Wrong policy store' }
    @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 42; Protocol = 'NetMgmt'; Id = 'tunnel' }
    @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 42; Protocol = 'Local'; Id = 'local' }
    @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 43; Protocol = 'NetMgmt'; Id = 'other' }
    @{ InterfaceAlias = 'Ethernet'; InterfaceIndex = 42; Protocol = 'NetMgmt'; Id = 'uplink' }
}
function Remove-NetRoute($InputObject, [switch]$Confirm) { $calls.Add('Route ' + $InputObject.Id) }
function Clear-DnsClientCache { $calls.Add('Flush') }

$addressesForTest = @(@{ InterfaceAlias = 'Ethernet'; InterfaceIndex = 1; IPAddress = '172.19.0.1' })
& $recover
if (($calls -join ',') -ne 'Flush') { throw 'Touched an unrelated adapter' }

$calls.Clear()
$addressesForTest += @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 42; IPAddress = '172.19.0.1' }
$addressesForTest += @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 42; IPAddress = 'fdfe:dcba:9876::1' }
& $recover
if (($calls -join ',') -ne 'DNS 42,Route tunnel,Flush') { throw 'Unexpected recovery operations' }

$calls.Clear()
$addressesForTest += @{ InterfaceAlias = 'RustBox'; InterfaceIndex = 43; IPAddress = '172.19.0.1' }
try {
    & $recover
    throw 'Ambiguous tunnel accepted'
} catch {
    if ($_.Exception.Message -ne 'Cannot identify the RustBox tunnel') { throw }
}
if ($calls.Count) { throw 'Changed an ambiguous adapter' }
# Prevent the deliberately caught error from becoming the shell's exit status.
exit 0
