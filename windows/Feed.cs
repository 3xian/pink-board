using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Net;
using System.Net.Http;
using System.Net.Http.Headers;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;

// Target the supported runtime even when compiling directly with the in-box csc.
[assembly: System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]

namespace PinkBoard {
  internal sealed class Profile {
    public string Origin { get; private set; }
    public string Token { get; private set; }
    public bool OnTop { get; private set; }

    public Profile(string origin, string token, bool onTop) {
      Uri uri;
      if (!Uri.TryCreate(origin.Trim(), UriKind.Absolute, out uri) || uri.AbsolutePath != "/" ||
          uri.UserInfo != "" || uri.Query != "" || uri.Fragment != "" ||
          (uri.Scheme != "https" && !(uri.Scheme == "http" && uri.IsLoopback)))
        throw new ArgumentException("Enter an HTTPS server URL, or HTTP on loopback.");
      if (string.IsNullOrWhiteSpace(token) || token.Length > 4096)
        throw new ArgumentException("Enter a valid token.");
      foreach (char c in token) if (c < 33 || c > 126)
        throw new ArgumentException("The token must not contain spaces or control characters.");
      Origin = uri.GetLeftPart(UriPartial.Authority);
      Token = token;
      OnTop = onTop;
    }
  }

  internal static class ProfileStore {
    private static readonly string Location = Path.Combine(
      Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "PinkBoard", "windows.profile");

    public static Profile Load() {
      try {
        var lines = Encoding.UTF8.GetString(ProtectedData.Unprotect(File.ReadAllBytes(Location),
          null, DataProtectionScope.CurrentUser)).Split('\n');
        if (lines.Length == 3) return new Profile(lines[0], lines[1], lines[2] == "1");
      } catch (IOException) { } catch (UnauthorizedAccessException) { }
      catch (CryptographicException) { } catch (ArgumentException) { }
      return null;
    }

    public static void Save(Profile profile) {
      var bytes = ProtectedData.Protect(Encoding.UTF8.GetBytes(profile.Origin + "\n" + profile.Token +
        "\n" + (profile.OnTop ? "1" : "0")), null, DataProtectionScope.CurrentUser);
      Directory.CreateDirectory(Path.GetDirectoryName(Location));
      string staging = Location + "." + Guid.NewGuid().ToString("N") + ".tmp";
      try {
        File.WriteAllBytes(staging, bytes);
        if (File.Exists(Location)) File.Replace(staging, Location, null);
        else File.Move(staging, Location);
      } finally {
        if (File.Exists(staging)) File.Delete(staging);
      }
    }
  }

  public sealed class BoardTask {
    public string id { get; set; }
    public string content { get; set; }
    public string difficulty { get; set; }
    public int progress { get; set; }
    public bool completed { get; set; }
    public string model { get; set; }
    public string thinking_level { get; set; }
    public string current_step { get; set; }
  }

  internal sealed class RejectedCredentialsException : Exception {}

  internal static class Feed {
    private const int MaxCharacters = 4 * 1024 * 1024;
    private static readonly HttpClient Http = new HttpClient(new HttpClientHandler {
      AllowAutoRedirect = false, UseCookies = false
    }) { Timeout = Timeout.InfiniteTimeSpan };

    public static async Task Listen(Profile profile, Action<List<BoardTask>> update, CancellationToken cancel) {
      using (var request = new HttpRequestMessage(HttpMethod.Get, profile.Origin + "/v1/events"))
      using (var handshake = CancellationTokenSource.CreateLinkedTokenSource(cancel)) {
        request.Headers.Authorization = new AuthenticationHeaderValue("Bearer", profile.Token);
        request.Headers.Accept.ParseAdd("text/event-stream");
        handshake.CancelAfter(TimeSpan.FromSeconds(12));
        using (var response = await Http.SendAsync(request, HttpCompletionOption.ResponseHeadersRead, handshake.Token)) {
          if (response.StatusCode == HttpStatusCode.Unauthorized || response.StatusCode == HttpStatusCode.Forbidden)
            throw new RejectedCredentialsException();
          response.EnsureSuccessStatusCode();
          if (response.Content.Headers.ContentType == null ||
              response.Content.Headers.ContentType.MediaType != "text/event-stream")
            throw new InvalidDataException("Expected an event stream.");
          using (var stream = await response.Content.ReadAsStreamAsync())
          using (var idle = CancellationTokenSource.CreateLinkedTokenSource(cancel))
          using (idle.Token.Register(stream.Dispose))
          using (var reader = new StreamReader(stream, new UTF8Encoding(false, true), true, 4096)) {
            idle.CancelAfter(TimeSpan.FromSeconds(45));
            await Read(reader, update, idle.Token, () => idle.CancelAfter(TimeSpan.FromSeconds(45)));
          }
        }
      }
    }

    public static async Task Read(TextReader reader, Action<List<BoardTask>> update,
                                  CancellationToken cancel, Action heartbeat) {
      string type = "";
      var eventData = new StringBuilder();
      var line = new StringBuilder();
      var chars = new char[4096];
      var json = new JavaScriptSerializer { MaxJsonLength = MaxCharacters, RecursionLimit = 16 };
      int length;
      while ((length = await reader.ReadAsync(chars, 0, chars.Length)) != 0) {
        cancel.ThrowIfCancellationRequested();
        heartbeat();
        for (int i = 0; i < length; i++) {
          char c = chars[i];
          if (c != '\n') {
            if (line.Length >= MaxCharacters) throw new InvalidDataException("Event line too large.");
            line.Append(c);
            continue;
          }
          if (line.Length != 0 && line[line.Length - 1] == '\r') line.Length--;
          string value = line.ToString();
          line.Clear();
          if (value == "") {
            if (type == "snapshot" && eventData.Length != 0) {
              update(ParseSnapshot(json.DeserializeObject(eventData.ToString())));
            }
            eventData.Clear();
            type = "";
          } else if (value[0] != ':') {
            int colon = value.IndexOf(':');
            string field = colon < 0 ? value : value.Substring(0, colon);
            string data = colon < 0 ? "" : value.Substring(colon + 1);
            if (data.StartsWith(" ", StringComparison.Ordinal)) data = data.Substring(1);
            if (field == "event") type = data;
            if (field == "data") {
              if ((long)eventData.Length + data.Length + 1 > MaxCharacters)
                throw new InvalidDataException("Event payload too large.");
              eventData.AppendLine(data);
            }
          }
        }
      }
    }

    private static List<BoardTask> ParseSnapshot(object value) {
      var snapshot = value as Dictionary<string, object>;
      object raw;
      if (snapshot == null || !snapshot.TryGetValue("tasks", out raw))
        throw new InvalidDataException("Missing board tasks.");
      var rows = raw as object[];
      if (rows == null || rows.Length > 256)
        throw new InvalidDataException("Invalid board tasks.");
      var tasks = new List<BoardTask>(rows.Length);
      var ids = new HashSet<string>(StringComparer.Ordinal);
      foreach (object row in rows) {
        var fields = row as Dictionary<string, object>;
        if (fields == null) throw new InvalidDataException("Invalid task.");
        string id = Field(fields, "id") as string;
        string content = Field(fields, "content") as string;
        string difficulty = Field(fields, "difficulty") as string;
        object progress = Field(fields, "progress");
        object completed = Field(fields, "completed");
        if (string.IsNullOrWhiteSpace(id) || !ids.Add(id) || string.IsNullOrWhiteSpace(content) ||
            (difficulty != "easy" && difficulty != "medium" && difficulty != "hard") ||
            !(progress is int) || (int)progress < 0 || (int)progress > 100 ||
            !(completed is bool) || (bool)completed != ((int)progress == 100))
          throw new InvalidDataException("Invalid task fields.");
        object model = Field(fields, "model");
        object thinking = Field(fields, "thinking_level");
        if ((model != null && !(model is string)) || (thinking != null && !(thinking is string)))
          throw new InvalidDataException("Invalid task labels.");
        tasks.Add(new BoardTask {
          id = id, content = content, difficulty = difficulty, progress = (int)progress,
          completed = (bool)completed, model = model as string, thinking_level = thinking as string,
          current_step = CurrentStep(Field(fields, "current_step"))
        });
      }
      return tasks;
    }

    private static string CurrentStep(object raw) {
      if (raw == null) return null;
      var value = raw as string;
      if (value == null) throw new InvalidDataException("Invalid current step.");
      foreach (char c in value)
        if (char.IsControl(c) || c == '\u2028' || c == '\u2029')
          throw new InvalidDataException("Current step must be a single line.");
      value = value.Trim();
      int length = 0;
      for (int i = 0; i < value.Length; i++) {
        if (++length > 100) throw new InvalidDataException("Current step is too long.");
        if (char.IsSurrogatePair(value, i)) i++;
        else if (char.IsSurrogate(value[i])) throw new InvalidDataException("Invalid current step.");
      }
      return value.Length == 0 ? null : value;
    }

    private static object Field(Dictionary<string, object> fields, string name) {
      object value;
      return fields.TryGetValue(name, out value) ? value : null;
    }

  }
}
