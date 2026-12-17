import Foundation
import Security

struct TestError: Error, CustomStringConvertible { var description: String; init(_ value: String) { description = value } }

@main
struct FeedTests {
    static func require(_ value: Bool, _ label: String) throws {
        if !value { throw TestError(label) }
    }

    @MainActor static func main() async {
        do {
            if CommandLine.arguments.count == 3, CommandLine.arguments[1] == "--rust" {
                try await rustInterop(executable: CommandLine.arguments[2])
                return
            }
            guard CommandLine.arguments.count == 2, let origin = BoardOrigin(CommandLine.arguments[1]) else {
                throw TestError("Pass the local synthetic fixture origin.")
            }
            try parsing()
            try origins()
            try settingsCompatibility()
            try await integration(origin)
            try await settingsConcurrency(origin)
            print("PASS: native protocol + localhost SSE + isolated credential lifecycle")
        } catch {
            fputs("FAIL: \(error)\n", stderr)
            exit(1)
        }
    }

    static func parsing() throws {
        let task = #"{"id":"a:1","content":"Build 🧪","difficulty":"hard","progress":42,"completed":false,"model":"Astra 6.2","thinking_level":"Max","current_step":"  Verifying  "}"#
        let empty = #"{"tasks":[]}"#
        let data = "{\"tasks\":[\(task)]}"
        let raw = "\u{FEFF}: heartbeat\r\n\r\nevent: unknown\ndata: garbage\n\nevent: snapshot\r\ndata: {\"tasks\":\r\ndata: [\(task)]}\r\n\r\nevent:snapshot\rdata:\(empty)\r\r"
        var parser = EventDecoder()
        var results: [BoardSnapshot] = []
        for b in raw.utf8 {
            if let snapshot = try parser.push(b) { results.append(snapshot) }
        }
        try require(results.count == 2 && results[1].tasks.isEmpty, "SSE frame dispatch; complete replacement")
        guard let t = results[0].tasks.first else { throw TestError("Missing first task") }
        try require(t.currentStep == "Verifying" && t.id == "a:1" && t.content == "Build 🧪" && t.difficulty.stars == 3 && t.attribution == "Astra 6.2 / Max", "UTF-8/metadata")
        let onlyLegacy = #"{"tasks":[{"id":"a","content":"Done","difficulty":"easy","progress":100,"completed":true}]}"#
        let legacy = try BoardSnapshot.decode(Data(onlyLegacy.utf8))
        try require(legacy.tasks[0].attribution.isEmpty && legacy.tasks[0].currentStep == nil, "legacy metadata")
        let zeroWidth = #"{"tasks":[{"id":"zw","content":"\u200B","difficulty":"easy","progress":0,"completed":false,"model":"Astra\u200B","current_step":" \u200B "}]}"#
        let zeroTask = try BoardSnapshot.decode(Data(zeroWidth.utf8)).tasks[0]
        try require(zeroTask.model == "Astra\u{200B}" && zeroTask.currentStep == "\u{200B}",
                    "treat U+200B exactly like the Rust wire format")
        let blanks = try BoardSnapshot.decode(Data(data.replacingOccurrences(of: "  Verifying  ", with: "  ").utf8))
        try require(blanks.tasks[0].currentStep == nil, "blank step")
        for bad in ["null", "[]", "{}", "{\"tasks\":[\(task),\(task)]}", data.replacingOccurrences(of: "42", with: "101"),
                    data.replacingOccurrences(of: "false", with: "true"), data.replacingOccurrences(of: "a:1", with: "a/b"),
                    data.replacingOccurrences(of: "Build 🧪", with: " "), data.replacingOccurrences(of: "Astra 6.2", with: " Astra 6.2"),
                    data.replacingOccurrences(of: "Max", with: String(repeating: "x", count: 25)),
                    data.replacingOccurrences(of: "  Verifying  ", with: "two\\nlines"),
                    data.replacingOccurrences(of: "  Verifying  ", with: String(repeating: "x", count: 101)),
                    "{\"tasks\":[" + (0..<257).map { task.replacingOccurrences(of: "a:1", with: "x\($0)") }.joined(separator: ",") + "]}"] {
            try require((try? BoardSnapshot.decode(Data(bad.utf8))) == nil, "invalid snapshot accepted")
        }
        var badUTF8 = EventDecoder()
        _ = try badUTF8.push(0xFF)
        do { _ = try badUTF8.push(10); throw TestError("invalid UTF-8 accepted") } catch FeedFailure.invalid {}
        var oversized = EventDecoder()
        do {
            for _ in 0..<(BoardSnapshot.maxBytes + 130) { _ = try oversized.push(65) }
            throw TestError("oversized line accepted")
        } catch FeedFailure.invalid {}
        print("PASS: fragmented UTF-8, heartbeats, unknown events, multiline frames, full replacement, metadata and validation limits")
    }

    static func origins() throws {
        for address in ["https://board.example", "HTTPS://BOARD.EXAMPLE:443/", "http://localhost:9090", "http://127.3.2.1", "http://[::1]:8787", "https://[2001:db8::1]:8443"] {
            try require(BoardOrigin(address) != nil, "valid origin \(address)")
        }
        for bad in ["http://remote.example", "http://127.0.0.1.remote", "http://127.1", "https://bob@remote", "https://remote:0", "https://remote:65536",
                    "https://remote/api", "https://remote?x", "https://remote/#x", "https://a\\b", "http://[::ffff:127.0.0.1]",
                    "https://remote:", "https://remote:hello", "https://%31%32%37.0.0.1", "https://foo bar",
                    "http://localhost.", "http://１２７.０.０.１", "http://127.0.0.1.", "http://0x7f000001", "http://0177.0.0.1",
                    "https://example.123", "https://example.0xA", "https://example.08", "https://0x100000000",
                    "https://valid.example\u{0000}.other.example", "https://valid.example＠other.example"] {
            try require(BoardOrigin(bad) == nil, "invalid origin \(bad)")
        }
        try require(BoardOrigin("HTTPS://BOARD.EXAMPLE:443/")?.value == "https://board.example", "origin canonicalization")
        // Captured from the prior Rust URL 2.5.9 client's exact Keychain origins.
        let legacy: [(String, String)] = [
            ("https://bücher.example", "https://xn--bcher-kva.example"),
            ("https://faß.de", "https://xn--fa-hia.de"),
            ("https://ΟΣ.example", "https://xn--0xai.example"),
            ("https://İ.example", "https://xn--i-9bb.example"),
            ("https://first。example。", "https://first.example."),
            ("https://BOARD.example.:443/", "https://board.example."),
            ("https://A_B.example", "https://a_b.example"),
            ("https://a+b.example", "https://a+b.example"),
            ("https://１２７.０.０.１", "https://127.0.0.1"),
            ("https://127.1:443/", "https://127.0.0.1"),
            ("https://0x7f000001", "https://127.0.0.1"),
            ("https://0177.0.0.1.", "https://127.0.0.1")
        ]
        for (input, account) in legacy {
            guard let origin = BoardOrigin(input) else { throw TestError("rejected legacy origin \(input)") }
            try require(origin.value == account && origin.eventsURL.absoluteString == account + "/v1/events" &&
                        origin == BoardOrigin(account), "legacy account and request authority match \(input)")
        }
        let distinct = ["https://board.example", "https://board.example.", "https://board.example:444",
                        "https://board_example", "https://board-example", "http://localhost", "https://localhost"]
        try require(Set(distinct.compactMap { BoardOrigin($0)?.value }).count == distinct.count,
                    "different scheme, host spellings and ports do not borrow accounts")
        try require(BoardOrigin("https://bücher.example./pink/", allowPath: true)?.eventsURL.absoluteString
                    == "https://xn--bcher-kva.example./pink/v1/events", "legacy path keeps exact tested authority")
        try require(BoardOrigin("https://[::ffff:192.0.2.1]:443")?.value == "https://[::ffff:c000:201]" &&
                    BoardOrigin("https://[::ffff:c000:201]")?.value == "https://[::ffff:c000:201]",
                    "preserve the older Keychain account for IPv4-mapped IPv6")
        try require(BoardCredentials.validToken("a!B2") && !BoardCredentials.validToken("a b") && !BoardCredentials.validToken("x\n") &&
                    !BoardCredentials.validToken(String(repeating: "a", count: 513)), "token grammar")
        print("PASS: previous Rust account canonicalization, exact URL authority, literal-only loopback HTTP, token grammar")
    }

    private static func fixtureStore() throws -> SettingsStore {
        let service = "app.pinkboard.test.\(UUID().uuidString)"
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(service, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false,
                                                attributes: [.posixPermissions: 0o700])
        return SettingsStore(service: service, folder: folder)
    }

    private static func removeToken(service: String, account: String) {
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                       kSecAttrAccount as String: account] as CFDictionary)
    }

    private static func settingsCompatibility() throws {
        let store = try fixtureStore()
        let officialExample = "https://board.example"
        let addressFile = store.folder.appendingPathComponent("server")
        let pinFile = store.folder.appendingPathComponent("always-on-top")
        let configFile = store.folder.appendingPathComponent("config.json")
        defer {
            removeToken(service: store.service, account: officialExample)
            try? FileManager.default.removeItem(at: store.folder)
        }
        func write(_ contents: String, to file: URL, mode: Int = 0o600) throws {
            try Data(contents.utf8).write(to: file)
            try FileManager.default.setAttributes([.posixPermissions: mode], ofItemAtPath: file.path)
        }
        try write(#"{"url":"https://old.example/pink/","token":"fixture-old-json"}"#, to: configFile)
        let old = try store.load()
        try require(old?.token == "fixture-old-json"
                    && old?.origin.eventsURL.absoluteString == "https://old.example/pink/v1/events", "private legacy configuration")
        let temp = try store.load(environment: ["PINK_BOARD_URL": "http://127.0.0.1:8800/preview/", "PINK_BOARD_TOKEN": "fixture-env"])
        try require(temp?.token == "fixture-env" && temp?.origin.eventsURL.absoluteString == "http://127.0.0.1:8800/preview/v1/events",
                    "old temporary override retains safe path")
        try require((try store.load(environment: ["PINK_BOARD_URL": officialExample])) == nil,
                    "partial override does not borrow old token")
        let defaultURL = try store.load(environment: ["PINK_BOARD_TOKEN": "fixture-env"])
        try require(defaultURL?.origin.value == "http://127.0.0.1:8787", "override default loopback")

        for invalid in [#"{"url":"https://old.example","url":"https://different.example","token":"fixture"}"#,
                        #"{"url":"https://old.example","\u0075rl":"https://different.example","token":"fixture"}"#,
                        #"{"token":"first","\u0074oken":"second"}"#,
                        #"{"token":"fixture","extra":"field"}"#,
                        #"{"token":"fixture",}"#] {
            try write(invalid, to: configFile)
            do { _ = try store.load(); throw TestError("ambiguous or malformed legacy JSON accepted") }
            catch FeedFailure.configuration {}
        }
        try write(#"{"\u0075rl":null,"token":"fixture"}"#, to: configFile)
        try require((try store.load())?.origin.value == "http://127.0.0.1:8787", "valid escaped key and null URL")

        try write(officialExample, to: addressFile)
        let inserted = SecItemAdd([kSecClass as String: kSecClassGenericPassword,
                                  kSecAttrService as String: store.service, kSecAttrAccount as String: officialExample,
                                  kSecValueData as String: Data("fixture-legacy-keychain".utf8)] as CFDictionary, nil)
        try require(inserted == errSecSuccess, "synthetic keychain fixture")
        try require((try store.load())?.token == "fixture-legacy-keychain", "address file uses same scope as legacy Keychain")
        try write("https://different.example", to: addressFile)
        do { _ = try store.load(); throw TestError("another origin inherited old token") } catch FeedFailure.storage {}
        try write(officialExample, to: addressFile, mode: 0o644)
        do { _ = try store.load(); throw TestError("insecure address file accepted") } catch FeedFailure.configuration {}
        try FileManager.default.removeItem(at: addressFile)
        try FileManager.default.createSymbolicLink(at: addressFile, withDestinationURL: configFile)
        do { _ = try store.load(); throw TestError("symlink address file accepted") } catch FeedFailure.configuration {}

        try write("off\n", to: pinFile)
        try require(!store.alwaysOnTop, "old pin setting")
        try store.setAlwaysOnTop(true)
        let mode = (try FileManager.default.attributesOfItem(atPath: pinFile.path))[.posixPermissions] as? NSNumber
        try require(store.alwaysOnTop && mode?.intValue == 0o600, "old pin format and private atomic write")
        print("PASS: legacy address + Keychain scope, private legacy config and window preference, temporary overrides, wrong-origin and insecure-file rejection")
    }

    @MainActor static func eventually(_ label: String, seconds: TimeInterval = 5, _ condition: () -> Bool) async throws {
        let end = Date().addingTimeInterval(seconds)
        while !condition() && Date() < end { try await Task.sleep(nanoseconds: 15_000_000) }
        try require(condition(), label)
    }

    @MainActor static func integration(_ origin: BoardOrigin) async throws {
        guard origin.eventsURL.host == "127.0.0.1" else { throw TestError("Loopback only.") }
        for (token, expected) in [("fixture-invalid", FeedFailure.rejected), ("fixture-redirect", .invalid), ("fixture-mime", .invalid), ("fixture-bad-frame", .invalid)] {
            do {
                _ = try await BoardFeed.verify(BoardCredentials(origin: origin, token: token))
                throw TestError("Bad candidate accepted: \(token)")
            } catch let error as FeedFailure { try require(error == expected, "wrong state \(token)") }
        }
        let store = try fixtureStore()
        defer {
            removeToken(service: store.service, account: origin.value)
            try? FileManager.default.removeItem(at: store.folder)
        }
        let badOverride = BoardModel(store: store)
        badOverride.start(environment: ["PINK_BOARD_URL": "http://remote.example"])
        try await eventually("invalid temporary setup resolved") { !badOverride.loadingConnection }
        try require(badOverride.selectedAddress == "" && !badOverride.live,
                    "invalid override cannot prefill a production origin")
        let overridden = BoardModel(store: store)
        overridden.start(environment: ["PINK_BOARD_URL": origin.value])
        try await eventually("temporary setup resolved") { !overridden.loadingConnection }
        try require(overridden.selectedAddress == origin.value, "partial temporary setup keeps the explicit origin")
        var temporary = false
        overridden.configure(address: origin.value, token: "fixture-valid") { temporary = true }
        try await eventually("verified session override") { temporary }
        try require(overridden.live && store.address == nil && (try store.load()) == nil,
                    "session override never persists a credential or address")
        overridden.demo(BoardSnapshot())
        let model = BoardModel(store: store)
        model.start()
        try await eventually("fresh setup resolved") { !model.loadingConnection }
        try require(model.status == "Set up" && store.address == nil, "fresh settings")
        var saves = 0
        model.configure(address: origin.value, token: "fixture-valid") { saves += 1 }
        try await eventually("verified connection persisted") { saves == 1 }
        try require((try store.load())?.token == "fixture-valid" && store.address == origin.value, "Keychain round-trip")
        try await eventually("received empty replacing update") { model.live && model.snapshot.tasks.isEmpty }
        model.configure(address: origin.value, token: "fixture-invalid") { saves += 1 }
        try await eventually("invalid candidate returned") { !model.verifying }
        try require(model.settingsError == FeedFailure.rejected.rawValue && saves == 1
                    && (try? store.load())?.token == "fixture-valid" && model.live, "bad attempt preserves verified credentials and stream")

        // The fixture emits transport heartbeats, never an authenticated snapshot.
        model.configure(address: origin.value, token: "fixture-slow") { saves += 1 }
        try await Task.sleep(nanoseconds: 200_000_000)
        model.cancelVerification()
        try require(!model.verifying && saves == 1 && model.live, "cancelled verification keeps old account")
        model.configure(address: origin.value, token: "fixture-slow") { saves += 1 }
        try await eventually("bounded verification times out despite heartbeats", seconds: 11) { !model.verifying }
        try require(model.settingsError == FeedFailure.offline.rawValue && saves == 1 && model.live
                    && (try? store.load())?.token == "fixture-valid", "timeout preserves active origin")

        model.configure(address: origin.value, token: "fixture-reconnect") { saves += 1 }
        try await eventually("opened first follow stream") { model.snapshot.tasks.first?.id == "connection-2" }
        try await eventually("transient disconnect retains last board") { model.status == FeedFailure.offline.rawValue && model.snapshot.tasks.first?.id == "connection-2" }
        try await eventually("reconnect receives new board") { model.live && model.snapshot.tasks.first?.id == "connection-3" }
        try require(saves == 2 && (try? store.load())?.token == "fixture-reconnect", "verified token replacement")
        let restarted = BoardModel(store: SettingsStore(service: store.service, folder: store.folder))
        restarted.start()
        try await eventually("restored exact saved origin after restart") { restarted.live && restarted.snapshot.tasks.first?.id == "connection-4" }
        restarted.demo(BoardSnapshot())

        model.configure(address: origin.value, token: "fixture-revoke") { saves += 1 }
        try await eventually("revoked token clears board") { model.status == FeedFailure.rejected.rawValue && model.snapshot.tasks.isEmpty }
        try await Task.sleep(nanoseconds: 1_250_000_000)
        let (response, _) = try await URLSession.shared.data(from: URL(string: origin.value + "/counts")!)
        let counts = try JSONDecoder().decode([String: Int].self, from: response)
        try require(counts["fixture-revoke"] == 2 && counts["redirect-target"] == nil, "no auth retry or redirect follow")
        try require(saves == 3, "successful credential switches")
        print("PASS: real ephemeral HTTP, MIME/redirect rejection, credential verification/cancel, Keychain isolation and restoration, stream replacement, retry, terminal auth")
    }
}
