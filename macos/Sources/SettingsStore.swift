import Darwin
import Foundation
import Security

protocol SettingsBackend: Sendable {
    var address: String? { get }
    var alwaysOnTop: Bool { get }
    func load(environment: [String: String]) throws -> BoardCredentials?
    func save(_ credentials: BoardCredentials) throws
    func setAlwaysOnTop(_ value: Bool) throws
}

// Security.framework and the private files are synchronous APIs. Keep them
// on a single serial lane that never executes on the caller's actor.
struct SettingsWorker: Sendable {
    struct Loaded: Sendable {
        let address: String?
        let result: Result<BoardCredentials?, FeedFailure>
    }

    private static let lane = DispatchQueue(label: "app.pinkboard.desktop.settings", qos: .userInitiated)
    private let backend: any SettingsBackend

    init(_ backend: any SettingsBackend) { self.backend = backend }

    func load(environment: [String: String]) async -> Loaded {
        await run { backend in
            let overridden = SettingsStore.hasOverride(environment)
            let overrideAddress = SettingsStore.overrideAddress(environment)
            do {
                let credentials = try backend.load(environment: environment)
                return Loaded(address: credentials?.origin.baseAddress ?? overrideAddress, result: .success(credentials))
            } catch {
                let address = overridden ? overrideAddress : backend.address
                return Loaded(address: address, result: .failure(error as? FeedFailure ?? .storage))
            }
        }
    }

    func alwaysOnTop() async -> Bool { await run { $0.alwaysOnTop } }

    func setAlwaysOnTop(_ value: Bool) async -> Bool {
        await run { backend in
            do { try backend.setAlwaysOnTop(value); return true } catch { return false }
        }
    }

    func save(_ credentials: BoardCredentials) async throws {
        let result: Result<Void, FeedFailure> = await run { backend in
            do { try backend.save(credentials); return .success(()) }
            catch { return .failure(error as? FeedFailure ?? .storage) }
        }
        try result.get()
    }

    private func run<Value: Sendable>(
        _ operation: @escaping @Sendable (any SettingsBackend) -> Value
    ) async -> Value {
        await withCheckedContinuation { continuation in
            Self.lane.async { [backend] in
                continuation.resume(returning: operation(backend))
            }
        }
    }
}

struct SettingsStore: SettingsBackend {
    static let desktopService = "app.pinkboard.desktop.token"
    static let desktop = Self(
        service: desktopService,
        folder: FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/Pink Board", isDirectory: true)
    )

    private static let local = "http://127.0.0.1:8787"
    private static let limit = 8192
    let service: String
    let folder: URL

    static func hasOverride(_ environment: [String: String]) -> Bool {
        environment["PINK_BOARD_URL"] != nil || environment["PINK_BOARD_TOKEN"] != nil
    }

    static func overrideAddress(_ environment: [String: String]) -> String? {
        guard hasOverride(environment) else { return nil }
        return validAddress(environment["PINK_BOARD_URL"] ?? local, allowPath: true)?.baseAddress
    }

    var address: String? {
        guard let data = try? readPrivate("server"), let raw = String(data: data, encoding: .utf8) else { return nil }
        return Self.validAddress(raw, allowPath: false)?.value
    }

    var alwaysOnTop: Bool {
        guard let data = try? readPrivate("always-on-top"),
              let raw = String(data: data, encoding: .utf8) else { return true }
        return raw.trimmingCharacters(in: .whitespacesAndNewlines) != "off"
    }

    func load(environment: [String: String] = [:]) throws -> BoardCredentials? {
        // The environment pair is temporary. Even a partial override cannot borrow a saved token.
        if Self.hasOverride(environment) {
            guard let origin = Self.validAddress(environment["PINK_BOARD_URL"] ?? Self.local, allowPath: true) else {
                throw FeedFailure.configuration
            }
            guard let token = environment["PINK_BOARD_TOKEN"] else { return nil }
            guard BoardCredentials.validToken(token) else { throw FeedFailure.configuration }
            return BoardCredentials(origin: origin, token: token)
        }
        if let data = try readPrivate("server") {
            guard let raw = String(data: data, encoding: .utf8),
                  let origin = Self.validAddress(raw, allowPath: false) else { throw FeedFailure.configuration }
            var query = key(origin)
            query[kSecMatchLimit as String] = kSecMatchLimitOne
            query[kSecReturnData as String] = true
            var object: CFTypeRef?
            guard SecItemCopyMatching(query as CFDictionary, &object) == errSecSuccess,
                  let data = object as? Data, let token = String(data: data, encoding: .utf8),
                  BoardCredentials.validToken(token) else { throw FeedFailure.storage }
            return BoardCredentials(origin: origin, token: token)
        }

        // Pre-Keychain releases used a private JSON file. Do not create, change, or
        // consult it as a fallback when a separate Keychain origin is present.
        guard let data = try readPrivate("config.json") else { return nil }
        guard let config = LegacyConfig(data), BoardCredentials.validToken(config.token),
              let origin = Self.validAddress(config.url ?? Self.local, allowPath: true)
        else { throw FeedFailure.configuration }
        return BoardCredentials(origin: origin, token: config.token)
    }

    func save(_ credentials: BoardCredentials) throws {
        try writePrivate(Data(credentials.origin.value.utf8), to: "server") {
            let query = key(credentials.origin)
            let values = [kSecValueData as String: Data(credentials.token.utf8)]
            let updated = SecItemUpdate(query as CFDictionary, values as CFDictionary)
            let result = updated == errSecItemNotFound
                ? SecItemAdd(query.merging(values) { _, new in new } as CFDictionary, nil) : updated
            guard result == errSecSuccess else { throw FeedFailure.storage }
        }
    }

    func setAlwaysOnTop(_ value: Bool) throws {
        try writePrivate(Data((value ? "on\n" : "off\n").utf8), to: "always-on-top")
    }

    private static func validAddress(_ raw: String, allowPath: Bool) -> BoardOrigin? {
        guard raw == raw.trimmingCharacters(in: .whitespacesAndNewlines) else { return nil }
        return BoardOrigin(raw, allowPath: allowPath)
    }

    private func key(_ origin: BoardOrigin) -> [String: Any] {
        [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
         kSecAttrAccount as String: origin.value]
    }

    private func readPrivate(_ name: String) throws -> Data? {
        let fd = open(folder.appendingPathComponent(name).path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK)
        if fd < 0 {
            if errno == ENOENT { return nil }
            throw FeedFailure.configuration
        }
        let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        defer { try? file.close() }
        var info = stat()
        guard fstat(fd, &info) == 0, (info.st_mode & S_IFMT) == S_IFREG,
              info.st_uid == geteuid(), (info.st_mode & 0o077) == 0,
              (0...Self.limit).contains(Int(info.st_size)),
              let data = try? file.read(upToCount: Self.limit + 1), data.count <= Self.limit
        else { throw FeedFailure.configuration }
        return data
    }

    private func writePrivate(_ data: Data, to name: String, beforeCommit: () throws -> Void = {}) throws {
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true,
                                                    attributes: [.posixPermissions: 0o700])
            let temp = folder.appendingPathComponent(".pinkboard-\(UUID().uuidString)")
            let fd = open(temp.path, O_WRONLY | O_CLOEXEC | O_NOFOLLOW | O_CREAT | O_EXCL, 0o600)
            guard fd >= 0 else { throw FeedFailure.storage }
            let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
            defer { try? file.close(); try? FileManager.default.removeItem(at: temp) }
            try file.write(contentsOf: data)
            try file.synchronize()
            try beforeCommit()
            guard rename(temp.path, folder.appendingPathComponent(name).path) == 0 else { throw FeedFailure.storage }
        } catch { throw FeedFailure.storage }
    }
}

// The old store was a flat JSON object. The normal Swift JSON decoders merge
// duplicate keys, so decode the string lexemes and require unique decoded names.
private struct LegacyConfig {
    let url: String?
    let token: String

    init?(_ data: Data) {
        var input = Input(Array(data))
        guard input.take(123) else { return nil } // {
        var seen = Set<String>()
        var parsedURL: String?
        var parsedToken: String?
        repeat {
            guard let key = input.string(), ["url", "token"].contains(key),
                  seen.insert(key).inserted, input.take(58) else { return nil } // :
            if key == "url", input.null() { continue }
            guard let value = input.string() else { return nil }
            if key == "url" { parsedURL = value } else { parsedToken = value }
        } while input.take(44) // ,
        guard input.take(125), input.finished(), let parsedToken else { return nil } // }
        url = parsedURL
        token = parsedToken
    }

    private struct Input {
        let bytes: [UInt8]
        private var index = 0
        init(_ bytes: [UInt8]) { self.bytes = bytes }

        private mutating func skipWhitespace() {
            while index < bytes.count, [9, 10, 13, 32].contains(bytes[index]) { index += 1 }
        }

        mutating func take(_ byte: UInt8) -> Bool {
            skipWhitespace()
            guard index < bytes.count, bytes[index] == byte else { return false }
            index += 1
            return true
        }

        mutating func null() -> Bool {
            skipWhitespace()
            let end = index + 4
            guard end <= bytes.count, bytes[index..<end].elementsEqual("null".utf8) else { return false }
            index = end
            return true
        }

        mutating func string() -> String? {
            guard take(34) else { return nil }
            let start = index - 1
            while index < bytes.count {
                let byte = bytes[index]
                index += 1
                if byte == 34 { return try? JSONDecoder().decode(String.self, from: Data(bytes[start..<index])) }
                if byte == 92 { index += 1 } // The decoder validates the complete escape sequence.
            }
            return nil
        }

        mutating func finished() -> Bool {
            skipWhitespace()
            return index == bytes.count
        }
    }
}
