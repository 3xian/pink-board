using System;
using System.Collections.Generic;
using System.IO;
using System.Net;
using System.Net.Http;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace PinkBoard {
  internal static class Tests {
    private const string Row = "{\"id\":\"task-1\",\"content\":\"Release \\u2605\",\"difficulty\":\"hard\"," +
      "\"progress\":68,\"completed\":false,\"model\":\"Astra 6.3\",\"thinking_level\":\"High\"}";

    private static void Main() {
      Check((ServicePointManager.SecurityProtocol &
        (SecurityProtocolType.Ssl3 | SecurityProtocolType.Tls | SecurityProtocolType.Tls11)) == 0,
        "modern TLS defaults");
      ValidateProfile();
      DecodeSnapshots().GetAwaiter().GetResult();
      DecodeSteps().GetAwaiter().GetResult();
      Network("200 OK", 2).GetAwaiter().GetResult();
      Network("401 Unauthorized", 0).GetAwaiter().GetResult();
      Network("302 Found", 0).GetAwaiter().GetResult();
      RejectMalformedSnapshots().GetAwaiter().GetResult();
      Network("200 OK", 0, "text/html").GetAwaiter().GetResult();
      Console.WriteLine("9 Windows client tests passed");
    }

    private static void ValidateProfile() {
      Check(new Profile("https://example.test/", "test-token", true).Origin == "https://example.test", "normalized origin");
      Check(new Profile("http://127.0.0.1:8787", "test-token", false).Token == "test-token", "local http");
      foreach (string forbidden in new[] { "http://example.test", "https://example.test/path", "https://u@example.test",
                                             "https://example.test?a=1", "https://example.test/#fragment" }) {
        try { new Profile(forbidden, "test-token", false); }
        catch (ArgumentException) { continue; }
        throw new Exception("Unsafe origin was accepted");
      }
      try { new Profile("https://example.test", "token\r\nInjected", false); }
      catch (ArgumentException) { return; }
      throw new Exception("Unsafe token was accepted");
    }

    private static async Task DecodeSnapshots() {
      var source = ": keep-alive\r\n\r\nevent: unknown\ndata: not-json\n\n" +
        "event: snapshot\r\ndata: {\"tasks\":[\r\ndata: " + Row + "\r\ndata: ]}\r\n\r\n" +
        "event: snapshot\ndata: {\"tasks\":[]}\n\nevent: snapshot\ndata: invalid";
      var snapshots = new List<List<BoardTask>>();
      int reads = 0;
      await Feed.Read(new StringReader(source), snapshots.Add, CancellationToken.None, () => reads++);
      Check(reads > 0 && snapshots.Count == 2, "event boundaries");
      Check(snapshots[0][0].progress == 68 && snapshots[0][0].model == "Astra 6.3" &&
          snapshots[0][0].thinking_level == "High" && snapshots[0][0].content == "Release \u2605", "task fields");
      Check(snapshots[1].Count == 0, "whole-list replacement");
    }

    private static string WithStep(string json) {
      return Row.Insert(1, "\"current_step\":" + json + ",");
    }

    private static async Task DecodeSteps() {
      var unicode = new string('x', 99) + "\U0001F50D";
      var rows = new[] { Row, WithStep("null"), WithStep("\"   \""), WithStep("\"  Checking API  \""), WithStep("\"" + unicode + "\"") };
      var snapshots = new List<List<BoardTask>>();
      foreach (var row in rows)
        await Feed.Read(new StringReader("event: snapshot\ndata: {\"tasks\":[" + row + "]}\n\n"),
          snapshots.Add, CancellationToken.None, () => {});
      Check(snapshots.Count == 5 && snapshots[0][0].current_step == null && snapshots[1][0].current_step == null &&
        snapshots[2][0].current_step == null && snapshots[3][0].current_step == "Checking API" &&
        snapshots[4][0].current_step == unicode, "legacy and single-line current steps");
    }

    private static async Task RejectMalformedSnapshots() {
      foreach (string row in new[] {
        Row.Replace("\"progress\":68,", ""),
        Row.Replace("\"completed\":false,", ""),
        Row.Replace("\"progress\":68", "\"progress\":\"68\""),
        Row.Replace("\"completed\":false", "\"completed\":\"false\""),
        Row.Replace("\"model\":\"Astra 6.3\"", "\"model\":1"),
        WithStep("false"), WithStep("\"a\\nb\""), WithStep("\"a\\u2028b\""),
        WithStep("\"" + new string('x', 101) + "\""),
        Row + "," + Row
      }) {
        var input = "event: snapshot\ndata: {\"tasks\":[" + row + "]}\n\n";
        try {
          await Feed.Read(new StringReader(input), tasks => {
            throw new Exception("An invalid snapshot was treated as authenticated.");
          }, CancellationToken.None, () => {});
        } catch (InvalidDataException) { continue; }
        throw new Exception("Invalid snapshot was not rejected.");
      }
    }

    private static async Task Network(string status, int expected, string mime = "text/event-stream") {
      var listener = new TcpListener(IPAddress.Loopback, 0);
      listener.Start();
      try {
        int port = ((IPEndPoint)listener.LocalEndpoint).Port;
        var profile = new Profile("http://127.0.0.1:" + port, "probe-token", true);
        var server = Task.Run(async () => {
          using (var socket = await listener.AcceptTcpClientAsync())
          using (var stream = socket.GetStream())
          using (var reader = new StreamReader(stream, Encoding.ASCII)) {
            var headers = new List<string>();
            string line;
            while (!string.IsNullOrEmpty(line = await reader.ReadLineAsync())) headers.Add(line);
            Check(headers.Count > 0 && headers[0] == "GET /v1/events HTTP/1.1", "SSE route");
            Check(headers.Exists(h => h.Equals("Authorization: Bearer probe-token", StringComparison.OrdinalIgnoreCase)),
              "bearer header");
            if (mime != "text/event-stream") {
              await Send(stream, "HTTP/1.1 200 OK\r\nContent-Type: " + mime +
                "\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
              return;
            }
            if (status == "200 OK") {
              await Send(stream, "HTTP/1.1 200 OK\r\nContent-Type: " + mime + "\r\nConnection: close\r\n\r\n");
              await Send(stream, ": heart\n\nevent: snapshot\ndata: {\"tasks\":[" + Row + "]}\n\n");
              await Send(stream, "event: snapshot\ndata: {\"tasks\":[]}\n\n");
            } else {
              await Send(stream, "HTTP/1.1 " + status + "\r\nContent-Length: 0\r\nConnection: close\r\n" +
                "Location: http://127.0.0.1:" + port + "/unsafe\r\n\r\n");
            }
          }
        });
        using (var cancel = new CancellationTokenSource(TimeSpan.FromSeconds(5))) {
          var snapshots = new List<List<BoardTask>>();
          Exception failure = null;
          try { await Feed.Listen(profile, snapshots.Add, cancel.Token); }
          catch (Exception e) { failure = e; }
          if (await Task.WhenAny(server, Task.Delay(TimeSpan.FromSeconds(5))) != server)
            throw new Exception("Loopback fixture did not complete.");
          await server;
          Check(snapshots.Count == expected, "number of snapshots for " + status);
          if (mime == "text/html") Check(failure is InvalidDataException, "wrong MIME rejected");
          else if (status == "200 OK") Check(failure == null && snapshots[1].Count == 0, "normal SSE closure");
          else if (status == "401 Unauthorized") Check(failure is RejectedCredentialsException, "unauthorized classification");
          else Check(failure is HttpRequestException && !listener.Pending(), "no redirect request");
        }
      } finally { listener.Stop(); }
    }

    private static async Task Send(NetworkStream stream, string data) {
      byte[] bytes = Encoding.UTF8.GetBytes(data);
      await stream.WriteAsync(bytes, 0, bytes.Length);
      await stream.FlushAsync();
    }

    private static void Check(bool pass, string message) {
      if (!pass) throw new Exception("Failed: " + message);
    }
  }
}
