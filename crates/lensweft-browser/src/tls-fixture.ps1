# Local-only negative control. No certificate store or key file.
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Threading;
public static class WrongCertificate {
    public static void Run() {
        using var key = RSA.Create(2048);
        var request = new CertificateRequest("CN=wrong.test", key,
            HashAlgorithmName.SHA256, RSASignaturePadding.Pkcs1);
        using var ephemeral = request.CreateSelfSigned(DateTimeOffset.UtcNow.AddMinutes(-5),
            DateTimeOffset.UtcNow.AddHours(1));
        // Schannel needs a named key. Reimport the in-memory PFX without
        // PersistKeySet and dispose the temporary key on exit.
        using var cert = X509CertificateLoader.LoadPkcs12(
            ephemeral.Export(X509ContentType.Pfx), null);
        var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        File.WriteAllText("port.tmp", ((IPEndPoint)listener.LocalEndpoint).Port.ToString());
        File.Move("port.tmp", "port");
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(65));
        while (!timeout.IsCancellationRequested) {
            if (File.Exists("stop")) return;
            if (!listener.Pending()) { Thread.Sleep(10); continue; }
            using var client = listener.AcceptTcpClientAsync(timeout.Token).AsTask().GetAwaiter().GetResult();
            using var stream = new SslStream(client.GetStream());
            var options = new SslServerAuthenticationOptions {
                ServerCertificateSelectionCallback = (_, name) => {
                    File.WriteAllText("sni", name == "pinned.test" ? "ok" : "wrong");
                    return cert;
                }
            };
            try {
                stream.AuthenticateAsServerAsync(options,timeout.Token).GetAwaiter().GetResult();
                stream.ReadTimeout = 3000;
                if (stream.ReadByte() >= 0) File.WriteAllText("application-data", "unexpected");
            } catch (IOException) {} catch (System.Security.Authentication.AuthenticationException) {}
        }
    }
}
'@
[WrongCertificate]::Run()
