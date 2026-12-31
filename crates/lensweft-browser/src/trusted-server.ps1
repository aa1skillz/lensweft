$ErrorActionPreference = 'Stop'
$cert = Get-Item "Cert:\CurrentUser\My\$env:FIXTURE_LEAF"
Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography.X509Certificates;
using System.Threading;
using System.Threading.Tasks;
public static class FixtureTls {
    static async Task Serve(TcpClient client, X509Certificate2 cert, int port, CancellationToken token) {
        using (client)
        using (var tls = new SslStream(client.GetStream()))
        using (var backend = new TcpClient()) {
            var options = new SslServerAuthenticationOptions {
                ServerCertificateSelectionCallback = (_, name) => {
                    if (name != "pinned.test") throw new IOException();
                    File.WriteAllText("sni", "ok");
                    return cert;
                }
            };
            await tls.AuthenticateAsServerAsync(options, token);
            var first = new byte[1];
            if (await tls.ReadAsync(first, token) == 0) return;
            await backend.ConnectAsync(IPAddress.Loopback, port, token);
            using var stream = backend.GetStream();
            await stream.WriteAsync(first, token);
            // The fixture closes after exactly one response.
            _ = tls.CopyToAsync(stream, token);
            await stream.CopyToAsync(tls, token);
            await tls.ShutdownAsync();
        }
    }
    public static void Run(X509Certificate2 cert, int port) {
        using var listener = new TcpListener(IPAddress.Loopback, 0);
        listener.Start();
        File.WriteAllText("port.tmp", ((IPEndPoint)listener.LocalEndpoint).Port.ToString());
        File.Move("port.tmp", "port");
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(65));
        while (!timeout.IsCancellationRequested && !File.Exists("stop")) {
            if (!listener.Pending()) { Thread.Sleep(10); continue; }
            _ = Serve(listener.AcceptTcpClient(), cert, port, timeout.Token);
        }
    }
}
'@
[FixtureTls]::Run($cert, [int]$env:FIXTURE_PORT)
