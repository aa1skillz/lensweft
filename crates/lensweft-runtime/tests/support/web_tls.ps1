# Disposable hosted Windows runner only. No private key leaves this process.
using namespace System.Net
using namespace System.Net.Sockets
using namespace System.Net.Security
using namespace System.Security.Authentication
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Requires a disposable hosted runner'
}

function New-Request([string]$name, [RSA]$key) {
    [CertificateRequest]::new("CN=$name", $key, [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
}

$now = [DateTimeOffset]::UtcNow
$issuer = New-Request ([Guid]::NewGuid().ToString()) ([RSA]::Create(2048))
$issuer.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($true, $true, 0, $true))
$ca = $issuer.CreateSelfSigned($now.AddHours(-2), $now.AddMinutes(15))
$public = [X509CertificateLoader]::LoadCertificate($ca.RawData)
$store = [X509Store]::new([StoreName]::Root, [StoreLocation]::CurrentUser)
$store.Open([OpenFlags]::ReadWrite)
try {
    $store.Add($public)
    while ($case = [Console]::ReadLine()) {
        $key = [RSA]::Create(2048)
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
            $cert = [RSACertificateExtensions]::CopyWithPrivateKey($leaf, $key)
        }
        $listener = [TcpListener]::new([IPAddress]::Loopback, 0)
        $listener.Start()
        try {
            [Console]::WriteLine($listener.LocalEndpoint.Port)
            $accept = $listener.AcceptTcpClientAsync()
            if (!$accept.Wait(15000)) { throw 'No request' }
            $client = $accept.Result
            $client.ReceiveTimeout = $client.SendTimeout = 10000
            $tls = [SslStream]::new($client.GetStream())
            try {
                $tls.AuthenticateAsServer($cert, ($case -eq 'client'), [SslProtocols]::Tls12, $false)
                $reader = [IO.StreamReader]::new($tls)
                if ($reader.ReadLine() -ne "GET /$case HTTP/1.1") { throw 'Unexpected request' }
                while ($line = $reader.ReadLine()) {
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
                $tls.Write($header, 0, $header.Length)
                $tls.Write($body, 0, $body.Length)
            } catch {
                if ($case -notin 'wrong','expired','untrusted','client','slow','large') { throw }
            } finally {
                $tls.Dispose()
                $client.Dispose()
            }
        } finally {
            $listener.Stop()
            $cert.Dispose()
            $key.Dispose()
        }
    }
} finally {
    $store.Remove($public)
    $store.Dispose()
    $ca.Dispose()
}
