import Darwin
import Foundation

enum FeedFailure: String, Error {
    case invalid = "Invalid board feed"
    case offline = "Disconnected"
    case rejected = "Token rejected"
    case storage = "Settings unavailable"
    case configuration = "Check your settings"
}

struct BoardTask: Decodable, Equatable, Identifiable, Sendable {
    enum Difficulty: String, Decodable, Sendable {
        case easy, medium, hard
        var stars: Int { self == .easy ? 1 : self == .medium ? 2 : 3 }
    }

    let id: String
    let content: String
    let difficulty: Difficulty
    let progress: Int
    let completed: Bool
    var model: String? = nil
    var thinkingLevel: String? = nil
    var currentStep: String? = nil
    var attribution: String { [model, thinkingLevel].compactMap { $0 }.joined(separator: " / ") }

    enum CodingKeys: String, CodingKey {
        case id, content, difficulty, progress, completed, model
        case thinkingLevel = "thinking_level", currentStep = "current_step"
    }
}

struct BoardSnapshot: Decodable, Equatable, Sendable {
    static let maxBytes = 1_048_576
    var tasks: [BoardTask] = []

    static func decode(_ bytes: Data) throws -> Self {
        guard bytes.count <= maxBytes,
              var board = try? JSONDecoder().decode(Self.self, from: bytes),
              board.tasks.count <= 256 else { throw FeedFailure.invalid }
        var ids = Set<String>()
        for i in board.tasks.indices {
            let t = board.tasks[i]
            guard (1...128).contains(t.id.utf8.count), t.id != ".", t.id != "..",
                  t.id.utf8.allSatisfy({ asciiAlnum($0) || [45, 46, 58, 95].contains($0) }),
                  ids.insert(t.id).inserted,
                  !wireTrim(t.content).isEmpty,
                  t.content.unicodeScalars.count <= 512,
                  !t.content.unicodeScalars.contains(where: { isControl($0) && ![9, 10, 13].contains($0.value) }),
                  (0...100).contains(t.progress), t.completed == (t.progress == 100),
                  validLabel(t.model, limit: 64), validLabel(t.thinkingLevel, limit: 24)
            else { throw FeedFailure.invalid }
            if let raw = t.currentStep {
                let trimmed = wireTrim(raw)
                guard !raw.unicodeScalars.contains(where: { isControl($0) || [0x2028, 0x2029].contains($0.value) }),
                      trimmed.unicodeScalars.count <= 100 else { throw FeedFailure.invalid }
                board.tasks[i].currentStep = trimmed.isEmpty ? nil : trimmed
            }
        }
        return board
    }

    private static func validLabel(_ value: String?, limit: Int) -> Bool {
        guard let value else { return true }
        return !value.isEmpty && value == wireTrim(value)
            && value.unicodeScalars.count <= limit && !value.unicodeScalars.contains(where: isControl)
    }
}

// Rust's str::trim uses the Unicode White_Space property, not Foundation's
// broader character set (whose U+200B membership would reject valid snapshots).
private func wireTrim(_ value: String) -> String {
    let scalars = value.unicodeScalars
    guard let first = scalars.firstIndex(where: { !$0.properties.isWhitespace }),
          let last = scalars.lastIndex(where: { !$0.properties.isWhitespace }) else { return "" }
    return String(scalars[first...last])
}

private func isControl(_ scalar: Unicode.Scalar) -> Bool { scalar.properties.generalCategory == .control }
private func asciiAlnum(_ c: UInt8) -> Bool {
    (48...57).contains(c) || (65...90).contains(c) || (97...122).contains(c)
}

// Parse across arbitrary UTF-8 and CR/LF boundaries. No single line or event can grow without bound.
struct EventDecoder {
    private var line = [UInt8]()
    private var data = Data()
    private var hadData = false
    private var snapshot = false
    private var previousCR = false
    private var firstLine = true

    mutating func push(_ byte: UInt8) throws -> BoardSnapshot? {
        if previousCR {
            previousCR = false
            if byte == 10 { return nil }
        }
        guard byte == 10 || byte == 13 else {
            guard line.count + data.count < BoardSnapshot.maxBytes + 128 else { throw FeedFailure.invalid }
            line.append(byte)
            return nil
        }
        previousCR = byte == 13
        if firstLine {
            firstLine = false
            if line.starts(with: [0xEF, 0xBB, 0xBF]) { line.removeFirst(3) }
        }
        defer { line.removeAll(keepingCapacity: true) }
        if line.isEmpty {
            defer { data.removeAll(keepingCapacity: true); hadData = false; snapshot = false }
            return snapshot ? try BoardSnapshot.decode(data) : nil
        }
        guard let raw = String(bytes: line, encoding: .utf8) else { throw FeedFailure.invalid }
        guard raw.first != ":" else { return nil }
        let fields = raw.split(separator: ":", maxSplits: 1, omittingEmptySubsequences: false)
        var value = fields.count == 2 ? fields[1] : ""
        if value.first == " " { value = value.dropFirst() }
        switch fields[0] {
        case "event": snapshot = value == "snapshot"
        case "data":
            if hadData { data.append(10) }
            data.append(contentsOf: value.utf8)
            hadData = true
            guard data.count <= BoardSnapshot.maxBytes else { throw FeedFailure.invalid }
        default: break
        }
        return nil
    }
}

struct BoardOrigin: Equatable, Sendable {
    let value: String
    let eventsURL: URL
    let baseAddress: String

    init?(_ address: String, allowPath: Bool = false) {
        let raw = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard raw.utf8.count <= 2048, let sep = raw.range(of: "://"),
              !raw.unicodeScalars.contains(where: {
                  $0.properties.isWhitespace || isControl($0) || "\\@?#".unicodeScalars.contains($0)
              }) else { return nil }
        let scheme = raw[..<sep.lowerBound].lowercased()
        guard scheme == "https" || scheme == "http" else { return nil }
        let rest = raw[sep.upperBound...]
        let split = rest.firstIndex(of: "/") ?? rest.endIndex
        let authority = rest[..<split]
        let path = rest[split...]
        guard !authority.isEmpty, !authority.contains("%"),
              allowPath || path.isEmpty || path == "/" else { return nil }

        let host: String
        let local: Bool
        let portPart: Substring
        if authority.first == "[" {
            guard let end = authority.firstIndex(of: "]") else { return nil }
            let literal = String(authority[authority.index(after: authority.startIndex)..<end]).lowercased()
            var ip = in6_addr()
            guard inet_pton(AF_INET6, literal, &ip) == 1 else { return nil }
            var canonical = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
            guard inet_ntop(AF_INET6, &ip, &canonical, socklen_t(canonical.count)) != nil else { return nil }
            var normalized = String(cString: canonical)
            // Darwin may print a dotted IPv4 suffix. Match the old Rust URL
            // account format, which serializes these final two segments as hex.
            if let colon = normalized.lastIndex(of: ":") {
                let tail = normalized[normalized.index(after: colon)...]
                let octets = tail.split(separator: ".").compactMap { UInt8($0) }
                if octets.count == 4 {
                    let first = (UInt16(octets[0]) << 8) | UInt16(octets[1])
                    let last = (UInt16(octets[2]) << 8) | UInt16(octets[3])
                    normalized = String(normalized[...colon]) + String(first, radix: 16) + ":" + String(last, radix: 16)
                }
            }
            host = "[\(normalized)]"
            local = normalized == "::1"
            portPart = authority[authority.index(after: end)...]
        } else {
            let end = authority.firstIndex(of: ":") ?? authority.endIndex
            let spelling = authority[..<end]
            guard let name = Self.canonicalHost(spelling) else { return nil }
            host = name
            local = Self.isLiteralLoopback(spelling)
            portPart = authority[end...]
        }
        guard scheme == "https" || local else { return nil }
        var port: UInt16?
        if !portPart.isEmpty {
            let digits = portPart.dropFirst()
            guard portPart.first == ":", !digits.isEmpty, digits.utf8.allSatisfy(Self.isDigit),
                  let n = UInt16(digits), n > 0 else { return nil }
            if n != (scheme == "https" ? 443 : 80) { port = n }
        }
        let normalized = "\(scheme)://\(host)" + (port.map { ":\($0)" } ?? "")
        let end = path.lastIndex(where: { $0 != "/" }).map { path.index(after: $0) } ?? path.startIndex
        let base = normalized + path[..<end]
        guard let url = URL(string: base + "/v1/events"), url.scheme == scheme, url.port == port.map(Int.init),
              let urlHost = url.host, urlHost == host || "[\(urlHost)]" == host,
              url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else { return nil }
        value = normalized
        baseAddress = base
        eventsURL = url
    }

    private static func isDigit(_ byte: UInt8) -> Bool { (48...57).contains(byte) }
    private static let regNamePunctuation = Set("-._~!$&'()*+,;=".utf8)

    private static func isLiteralLoopback(_ spelling: Substring) -> Bool {
        if spelling.utf8.allSatisfy({ $0 < 128 }) && spelling.lowercased() == "localhost" { return true }
        let octets = spelling.split(separator: ".", omittingEmptySubsequences: false)
        return octets.count == 4 && octets[0] == "127"
            && octets.allSatisfy { s in UInt8(s).map { String($0) == s } ?? false }
    }

    private static func canonicalHost(_ spelling: Substring) -> String? {
        // Saved Rust accounts already use ASCII. Use Foundation's IDNA conversion
        // for names typed or read from an older configuration, never for HTTP eligibility.
        let ascii: String
        if spelling.utf8.allSatisfy({ $0 < 128 }) {
            ascii = spelling.lowercased()
        } else {
            guard let parsed = URL(string: "https://\(spelling)/"), let host = parsed.host,
                  parsed.absoluteString == "https://\(host)/" else { return nil }
            ascii = host.lowercased()
        }
        guard ascii.utf8.contains(where: { $0 != 46 }),
              ascii.utf8.allSatisfy({ asciiAlnum($0) || regNamePunctuation.contains($0) }) else { return nil }

        // Keep a trailing DNS root dot, e.g. board.example., but recognize numeric
        // hosts the same way as the Rust URL parser before matching an account.
        var parts = ascii.split(separator: ".", omittingEmptySubsequences: false)
        if parts.last?.isEmpty == true { parts.removeLast() }
        guard let last = parts.last, !last.isEmpty,
              last.utf8.allSatisfy(isDigit) || ipv4Part(last) != nil else { return ascii }
        let numbers = parts.compactMap { part -> UInt64? in
            guard let (digits, radix) = ipv4Part(part) else { return nil }
            return digits.isEmpty ? 0 : UInt64(digits, radix: radix)
        }
        guard (1...4).contains(parts.count), numbers.count == parts.count, let tail = numbers.last,
              tail < UInt64(1) << (8 * (5 - parts.count)),
              numbers.dropLast().allSatisfy({ $0 < 256 }) else { return nil }
        let ip = numbers.dropLast().enumerated().reduce(tail) { $0 | ($1.element << (8 * (3 - $1.offset))) }
        return [24, 16, 8, 0].map { String((ip >> $0) & 255) }.joined(separator: ".")
    }

    private static func ipv4Part(_ part: Substring) -> (Substring, Int)? {
        guard !part.isEmpty else { return nil }
        if part.hasPrefix("0x") {
            let tail = part.dropFirst(2)
            return tail.utf8.allSatisfy({ isDigit($0) || (97...102).contains($0) }) ? (tail, 16) : nil
        }
        if part.utf8.count > 1 && part.first == "0" {
            let tail = part.dropFirst()
            return tail.utf8.allSatisfy({ (48...55).contains($0) }) ? (tail, 8) : nil
        }
        return part.utf8.allSatisfy(isDigit) ? (part, 10) : nil
    }
}

struct BoardCredentials: Sendable {
    let origin: BoardOrigin
    let token: String
    static func validToken(_ token: String) -> Bool {
        (1...512).contains(token.utf8.count) && token.utf8.allSatisfy { (33...126).contains($0) }
    }
}

private final class NoRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
}

enum BoardFeed {
    @discardableResult
    static func read(_ credentials: BoardCredentials, firstOnly: Bool = false,
                     receive: @Sendable (BoardSnapshot) async throws -> Void = { _ in }) async throws -> BoardSnapshot {
        // No cookies, shared cache, credential storage, redirects or platform-auth fallback.
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForRequest = firstOnly ? 8 : 45
        config.timeoutIntervalForResource = 7 * 24 * 3600
        let session = URLSession(configuration: config, delegate: NoRedirects(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        return try await withTaskCancellationHandler {
            try Task.checkCancellation()
            var request = URLRequest(url: credentials.origin.eventsURL, cachePolicy: .reloadIgnoringLocalCacheData,
                                     timeoutInterval: config.timeoutIntervalForRequest)
            request.setValue("Bearer \(credentials.token)", forHTTPHeaderField: "Authorization")
            request.setValue("text/event-stream", forHTTPHeaderField: "Accept")
            let (bytes, response) = try await session.bytes(for: request)
            guard let http = response as? HTTPURLResponse else { throw FeedFailure.invalid }
            switch http.statusCode {
            case 401, 403: throw FeedFailure.rejected
            case 500...599: throw FeedFailure.offline
            case 200: break
            default: throw FeedFailure.invalid
            }
            guard http.mimeType?.lowercased() == "text/event-stream" else { throw FeedFailure.invalid }
            var parser = EventDecoder()
            for try await byte in bytes {
                if let update = try parser.push(byte) {
                    try Task.checkCancellation()
                    if firstOnly { return update }
                    try await receive(update)
                }
            }
            throw FeedFailure.offline
        } onCancel: {
            session.invalidateAndCancel()
        }
    }

    // Keep-alives or unrelated events must not let a candidate bypass the wall clock deadline.
    static func verify(_ credentials: BoardCredentials) async throws -> BoardSnapshot {
        try await withThrowingTaskGroup(of: BoardSnapshot.self) { group in
            group.addTask { try await read(credentials, firstOnly: true) }
            group.addTask {
                try await Task.sleep(nanoseconds: 8_000_000_000)
                throw FeedFailure.offline
            }
            defer { group.cancelAll() }
            guard let first = try await group.next() else { throw FeedFailure.offline }
            return first
        }
    }
}
