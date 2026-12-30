# Disposable hosted Windows runner only. No private key leaves this process.
using namespace System.Net
using namespace System.Net.Sockets
using namespace System.Net.Security
using namespace System.Security.Authentication
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates

param(
    [Parameter(Mandatory)][string]$TrustMarker,
    [string]$Cases,
    [switch]$Cleanup
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Requires a disposable hosted runner'
}

function New-RootStore {
    [X509Store]::new([StoreName]::Root, [StoreLocation]::LocalMachine)
}

function Remove-FixtureTrust {
    $thumbprint = [IO.File]::ReadAllText($TrustMarker)
    if ($thumbprint -cnotmatch '\A[0-9A-F]{40}\z') { throw 'Invalid trust marker' }
    $store = New-RootStore
    try {
        $store.Open([OpenFlags]::ReadWrite)
        $roots = $store.Certificates.Find([X509FindType]::FindByThumbprint, $thumbprint, $false)
        $store.RemoveRange($roots)
        if ($store.Certificates.Find([X509FindType]::FindByThumbprint, $thumbprint, $false).Count) {
            throw 'Temporary root is still trusted'
        }
        [IO.File]::Delete($TrustMarker)
        [Console]::Error.WriteLine('web TLS fixture trust cleanup: removed temporary root')
    } finally {
        $store.Dispose()
    }
}

function New-Request([string]$name, [RSA]$key) {
    [CertificateRequest]::new("CN=$name", $key, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
}

function Set-Phase([string]$name) {
    $script:phase = $name
    [Console]::Error.WriteLine("web TLS $case $phase")
}

function Write-FixtureError([Exception]$exception) {
    while ($exception) {
        [Console]::Error.WriteLine("web TLS $case ${phase}: $($exception.GetType().FullName): $($exception.Message)")
        $exception = $exception.InnerException
    }
}

function Import-ServerCertificate([X509Certificate2]$certificate) {
    # Schannel needs a key container for server authentication. UserKeySet
    # without PersistKeySet makes .NET delete that container on disposal.
    $password = [Guid]::NewGuid().ToString('N')
    $pfx = $certificate.Export([X509ContentType]::Pkcs12, $password)
    try {
        [X509CertificateLoader]::LoadPkcs12(
            $pfx, $password, [X509KeyStorageFlags]::UserKeySet, [Pkcs12LoaderLimits]::Defaults
        )
    } finally {
        [Array]::Clear($pfx, 0, $pfx.Length)
    }
}

function Serve-Case {
    $key = [RSA]::Create(2048)
    $cert = $listener = $client = $tls = $reader = $answerBudget = $null
    try {
        Set-Phase 'listen'
        $request = New-Request 'localhost' $key
        $names = [SubjectAlternativeNameBuilder]::new()
        if ($case -eq 'wrong') { $names.AddDnsName('wrong.example') }
        else { $names.AddIpAddress([IPAddress]::Loopback) }
        $request.CertificateExtensions.Add($names.Build())
        $end = if ($case -eq 'expired') { $now.AddMinutes(-5) } else { $now.AddMinutes(10) }
        if ($case -eq 'untrusted') {
            $cert = $request.CreateSelfSigned($now.AddHours(-1), $end)
        } else {
            $leaf = $request.Create($ca, $now.AddHours(-1), $end, [Guid]::NewGuid().ToByteArray())
            try {
                $cert = [RSACertificateExtensions]::CopyWithPrivateKey($leaf, $key)
            } finally {
                $leaf.Dispose()
            }
        }

        $ephemeral = $cert
        try {
            $cert = Import-ServerCertificate $ephemeral
        } finally {
            $ephemeral.Dispose()
        }

        $listener = [TcpListener]::new([IPAddress]::Loopback, 0)
        $listener.Start()
        Set-Phase 'accept'
        [Console]::WriteLine("listen $case $($listener.LocalEndpoint.Port)")
        $client = $listener.AcceptTcpClientAsync().WaitAsync([TimeSpan]::FromSeconds(10)).GetAwaiter().GetResult()

        Set-Phase 'TLS'
        $tls = [SslStream]::new($client.GetStream())
        $options = [SslServerAuthenticationOptions]::new()
        $options.ServerCertificate = $cert
        $options.ClientCertificateRequired = ($case -eq 'client')
        $options.EnabledSslProtocols = [SslProtocols]::Tls12
        $null = $tls.AuthenticateAsServerAsync($options, [Threading.CancellationToken]::None).WaitAsync(
            [TimeSpan]::FromSeconds(10)
        ).GetAwaiter().GetResult()

        Set-Phase 'answer'
        $answerBudget = [Threading.CancellationTokenSource]::new(10000)
        $token = $answerBudget.Token
        $reader = [IO.StreamReader]::new($tls)
        $requestLine = $reader.ReadLineAsync($token).AsTask().GetAwaiter().GetResult()
        if ($null -eq $requestLine) { throw [IO.EndOfStreamException]::new('Peer closed before request') }
        if ($requestLine -ne "GET /$case HTTP/1.1") { throw 'Unexpected request' }
        while ($line = $reader.ReadLineAsync($token).AsTask().GetAwaiter().GetResult()) {
            if ($line -match '^(Cookie|Authorization|Proxy-Authorization):') { throw 'Unexpected credentials' }
        }
        $status = '200 OK'
        $type = 'application/json'
        $body = [Text.Encoding]::UTF8.GetBytes('{"count":2}')
        switch ($case) {
            'csv' { $type = 'text/csv; charset=windows-1252'; $body = [Text.Encoding]::Latin1.GetBytes("id,name`n1,café") }
            'missing' { $status = '404 Not Found' }
            'error' { $status = '500 Server Error' }
            'redirect' { $status = "302 Found`r`nLocation: /other`r`nSet-Cookie: demo=1" }
            'login' { $status = "401 Unauthorized`r`nWWW-Authenticate: Negotiate" }
            'slow' { [Console]::WriteLine('waiting'); Start-Sleep -Seconds 2 }
            'large' { $body = [byte[]]::new(16MB + 1) }
        }
        $length = $body.Length + [int]($case -eq 'broken')
        $head = "HTTP/1.1 $status`r`nContent-Type: $type`r`nContent-Length: $length`r`nConnection: close`r`n`r`n"
        $header = [Text.Encoding]::ASCII.GetBytes($head)
        $null = $tls.WriteAsync($header, 0, $header.Length, $token).GetAwaiter().GetResult()
        $null = $tls.WriteAsync($body, 0, $body.Length, $token).GetAwaiter().GetResult()
    } catch {
        Write-FixtureError $_.Exception
        $cause = $_.Exception.InnerException ?? $_.Exception
        $peerClosed = $cause -is [IO.IOException] -or $cause -is [SocketException]
        $tlsRejected = $peerClosed -or $cause -is [AuthenticationException]
        if (($phase -in 'TLS','answer' -and $case -in 'wrong','expired','untrusted','client' -and $tlsRejected) -or
            ($phase -eq 'answer' -and $case -in 'slow','large' -and $peerClosed)) {
            return
        }
        throw
    } finally {
        if ($answerBudget) { $answerBudget.Dispose() }
        if ($reader) { $reader.Dispose() }
        if ($tls) { $tls.Dispose() }
        if ($client) { $client.Dispose() }
        if ($listener) { $listener.Stop() }
        if ($cert) { $cert.Dispose() }
        $key.Dispose()
    }
}

$case = 'fixture'
Set-Phase 'start'
try {
    if ($Cleanup) {
        Set-Phase 'trust cleanup'
        Remove-FixtureTrust
        exit 0
    }
    [Console]::WriteLine('started')
    $now = [DateTimeOffset]::UtcNow
    $issuerKey = [RSA]::Create(2048)
    try {
        $issuer = New-Request ([Guid]::NewGuid().ToString()) $issuerKey
        $issuer.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($true, $true, 0, $true))
        $ca = $issuer.CreateSelfSigned($now.AddHours(-2), $now.AddMinutes(15))
        try {
            $public = [X509CertificateLoader]::LoadCertificate($ca.RawData)
            $store = New-RootStore
            try {
                # Publish the thumbprint before any mutation so the parent can clean up after a kill.
                [IO.File]::WriteAllText($TrustMarker, $public.Thumbprint)
                Set-Phase 'trust open LocalMachine Root'
                $store.Open([OpenFlags]::ReadWrite)
                Set-Phase 'trust add LocalMachine Root'
                $store.Add($public)
                [Console]::Error.WriteLine('web TLS fixture trust: installed temporary root')
                [Console]::WriteLine('trusted')
                foreach ($case in $Cases.Split(',')) {
                    Serve-Case
                    [Console]::WriteLine("done $case")
                }
            } finally {
                $store.Dispose()
                $public.Dispose()
                if ([IO.File]::Exists($TrustMarker)) {
                    try { Remove-FixtureTrust }
                    catch { throw "web TLS fixture trust cleanup: $($_.Exception.GetBaseException().Message)" }
                }
            }
        } finally {
            $ca.Dispose()
        }
    } finally {
        $issuerKey.Dispose()
    }
} catch {
    Write-FixtureError $_.Exception
    exit 1
}
