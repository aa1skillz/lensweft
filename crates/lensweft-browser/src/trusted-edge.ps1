# Run only on an isolated hosted Windows runner. Trust lasts for one test.
param([switch]$LiveNote)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Hosted Windows required'
}
$my = 'Cert:\CurrentUser\My'
$expires = (Get-Date).AddHours(1)
$ca = New-SelfSignedCertificate -Type Custom -Subject "CN=Fixture-$([guid]::NewGuid())" `
    -CertStoreLocation $my -KeyUsage CertSign,CRLSign -NotAfter $expires `
    -TextExtension '2.5.29.19={critical}{text}ca=1&pathlength=0'
$trusted = "Cert:\LocalMachine\Root\$($ca.Thumbprint)"
$leaf = $null
try {
    $leaf = New-SelfSignedCertificate -DnsName pinned.test -Signer $ca -CertStoreLocation $my `
        -NotAfter $expires.AddMinutes(-5) -Type SSLServerAuthentication
    $file = Join-Path $env:RUNNER_TEMP "$($ca.Thumbprint).cer"
    Export-Certificate -Cert $ca -FilePath $file | Out-Null
    Import-Certificate -FilePath $file -CertStoreLocation Cert:\LocalMachine\Root | Out-Null
    $env:FIXTURE_LEAF = $leaf.Thumbprint
    $env:FIXTURE_DONE = Join-Path $env:RUNNER_TEMP ([guid]::NewGuid().ToString())
    $features = if ($LiveNote) { @('--features', 'live-note') } else { @() }
    cargo test -p lensweft-browser --locked @features -- --ignored --exact fixture::orders::trusted_https --nocapture
    if ($LASTEXITCODE -ne 0 -or !(Test-Path $env:FIXTURE_DONE) -or (Get-Content -Raw $env:FIXTURE_DONE) -ne 'complete') { throw 'Trusted flow failed' }
} finally {
    if (Test-Path $trusted) { Remove-Item $trusted -Force }
    if ($env:FIXTURE_DONE -and (Test-Path $env:FIXTURE_DONE)) { Remove-Item $env:FIXTURE_DONE }
    if ($leaf) { Remove-Item "$my\$($leaf.Thumbprint)" -DeleteKey -Force }
    Remove-Item "$my\$($ca.Thumbprint)" -DeleteKey -Force
    if ($file -and (Test-Path $file)) { Remove-Item $file -Force }
    if (Test-Path $trusted) { throw 'Root removal failed' }
}
