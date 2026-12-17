import Foundation

@MainActor
private final class CapturedBoard {
    var latest: BoardSnapshot?
    func receive(_ snapshot: BoardSnapshot) { latest = snapshot }
}

extension FeedTests {
    // The write requests below belong only to the test fixture. The application has no write endpoint.
    @MainActor static func rustInterop(executable: String) async throws {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.environment = ["PINK_BOARD_BIND": "127.0.0.1:0", "PINK_BOARD_TOKEN": "fixture-interop"]
        let diagnostics = Pipe()
        process.standardError = diagnostics
        try process.run()
        defer {
            if process.isRunning { process.terminate() }
            process.waitUntilExit()
        }
        var line = Data()
        while !line.contains(10) && line.count < 1024 {
            let part = diagnostics.fileHandleForReading.availableData
            if part.isEmpty { break }
            line.append(part)
        }
        let banner = String(decoding: line, as: UTF8.self)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let prefix = "Pink Board listening on 127.0.0.1:"
        guard banner.hasPrefix(prefix), let port = UInt16(banner.dropFirst(prefix.count)),
              let origin = BoardOrigin("http://127.0.0.1:\(port)") else { throw TestError("No private Rust listener.") }
        let credentials = BoardCredentials(origin: origin, token: "fixture-interop")
        let observed = CapturedBoard()
        let monitor = Task {
            _ = try await BoardFeed.read(credentials) { next in await observed.receive(next) }
        }
        defer { monitor.cancel() }
        try await eventually("fresh Rust server emitted an empty board") { observed.latest?.tasks.isEmpty == true }

        let samples = #"{"tasks":[{"id":"interop:1","content":"Check native reader 🧪","difficulty":"medium","progress":51,"completed":false,"current_step":"  Receiving events\u200B  ","model":"Astra 6.2\u200B","thinking_level":"Max"},{"id":"interop:2","content":"Legacy format","difficulty":"easy","progress":100,"completed":true}]}"#
        let updates = [samples, #"{"tasks":[]}"#]
        for body in updates {
            var request = URLRequest(url: URL(string: origin.value + "/v1/tasks")!, timeoutInterval: 3)
            request.httpMethod = "POST"
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            request.setValue("Bearer fixture-interop", forHTTPHeaderField: "Authorization")
            request.httpBody = Data(body.utf8)
            let (data, response) = try await URLSession.shared.data(for: request)
            try require((response as? HTTPURLResponse)?.statusCode == 200, "Rust fixture rejected synthetic data")
            let acknowledged = try BoardSnapshot.decode(data)
            try require(acknowledged == (try BoardSnapshot.decode(Data(body.utf8))), "server acknowledgement changed content")
            try await eventually("Rust POST to native SSE update") { observed.latest == acknowledged }
        }
        do {
            _ = try await BoardFeed.verify(BoardCredentials(origin: origin, token: "fixture-wrong"))
            throw TestError("Rust accepted invalid token")
        } catch FeedFailure.rejected {}
        print("PASS: actual Rust server → Swift reader on ephemeral loopback, empty initial snapshot, update, legacy row, Unicode metadata, full clear, rejected token")
    }
}
