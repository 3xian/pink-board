import Foundation

private final class SlowSettingsFixture: SettingsBackend, @unchecked Sendable {
    private let lock = NSLock()
    private var operations = [String]()
    private var background = true
    let readGate = DispatchSemaphore(value: 0)
    let saveGate = DispatchSemaphore(value: 0)
    let origin: BoardOrigin

    init(_ origin: BoardOrigin) { self.origin = origin }

    var activity: ([String], Bool) {
        lock.lock()
        defer { lock.unlock() }
        return (operations, background)
    }

    private func record(_ operation: String) -> Int {
        lock.lock()
        defer { lock.unlock() }
        operations.append(operation)
        background = background && !Thread.isMainThread
        return operations.filter { $0 == operation }.count
    }

    var address: String? { origin.value }
    var alwaysOnTop: Bool {
        _ = record("read level")
        return false
    }
    func load(environment _: [String: String]) throws -> BoardCredentials? {
        _ = record("load")
        guard readGate.wait(timeout: .now() + 5) == .success else { throw FeedFailure.storage }
        return BoardCredentials(origin: origin, token: "fixture-valid")
    }
    func save(_ credentials: BoardCredentials) throws {
        let count = record("save")
        guard saveGate.wait(timeout: .now() + 5) == .success,
              credentials.token == "fixture-reconnect", count > 1 else { throw FeedFailure.storage }
    }
    func setAlwaysOnTop(_: Bool) throws { _ = record("write level") }
}

extension FeedTests {
    @MainActor static func settingsConcurrency(_ origin: BoardOrigin) async throws {
        let slow = SlowSettingsFixture(origin)
        defer {
            slow.readGate.signal()
            slow.saveGate.signal()
            slow.saveGate.signal()
        }
        let model = BoardModel(store: slow)
        var successes = 0
        model.start()
        try await eventually("the synthetic settings load started") { slow.activity.0 == ["load"] }
        model.configure(address: origin.value, token: "fixture-reconnect") { successes += 1 }
        try require(model.loadingConnection && model.selectedAddress == nil && !model.verifying && successes == 0,
                    "unresolved startup cannot accept a token for a fallback origin")
        let windowRead = Task { await model.settings.alwaysOnTop() }
        try await Task.sleep(nanoseconds: 60_000_000)
        try require(slow.activity.0 == ["load"] && slow.activity.1 && Thread.isMainThread,
                    "the app is responsive while a background settings load serializes preference work")
        slow.readGate.signal()
        let read = await windowRead.value
        try require(!read, "previous window preference returned")
        try await eventually("previous verified feed established") { model.live && model.snapshot.tasks.isEmpty }
        try require(!model.loadingConnection && model.selectedAddress == origin.value,
                    "the verified custom startup origin enables the credentials form")

        model.configure(address: origin.value, token: "fixture-slow") { successes += 1 }
        try await Task.sleep(nanoseconds: 80_000_000)
        try require(model.cancelVerification() && !model.verifying, "network verification is cancellable")
        try require(slow.activity.0 == ["load", "read level"] && model.live,
                    "cancelled verification did not touch storage or active feed")
        var quitReplies = 0
        model.configure(address: origin.value, token: "fixture-slow") { successes += 1 }
        try require(model.prepareToTerminate { quitReplies += 1 } && !model.verifying && quitReplies == 0,
                    "Quit cancels verification without waiting for an unrelated feed")

        model.configure(address: origin.value, token: "fixture-reconnect") { successes += 1 }
        try await eventually("authenticated candidate is saving") { model.saving && slow.activity.0.last == "save" }
        let windowWrite = Task { await model.settings.setAlwaysOnTop(true) }
        try await Task.sleep(nanoseconds: 60_000_000)
        try require(!model.cancelVerification() && model.live && model.snapshot.tasks.isEmpty
                    && slow.activity.0 == ["load", "read level", "save"] && slow.activity.1,
                    "commit is not cancellable, old feed remains, and preference writes are queued")
        try require(!model.prepareToTerminate { quitReplies += 1 } && quitReplies == 0,
                    "Quit defers until the authorized commit settles")
        slow.saveGate.signal()
        let written = await windowWrite.value
        try require(written, "queued window preference saved")
        try await eventually("failed commit completes and releases deferred Quit") {
            !model.saving && model.settingsError == FeedFailure.storage.rawValue && quitReplies == 1
        }
        try require(successes == 0 && model.live && model.snapshot.tasks.isEmpty, "failed save does not replace the old feed")

        model.configure(address: origin.value, token: "fixture-reconnect") { successes += 1 }
        try await eventually("second authenticated candidate is saving") {
            model.saving && slow.activity.0 == ["load", "read level", "save", "write level", "save"]
        }
        try require(!model.prepareToTerminate { quitReplies += 1 } && quitReplies == 1,
                    "Quit is still deferred during a retry commit")
        slow.saveGate.signal()
        try await eventually("successful commit replaces the old feed and releases Quit") {
            successes == 1 && !model.saving && model.live && quitReplies == 2
        }
        try require(!model.snapshot.tasks.isEmpty && slow.activity.1, "only the saved candidate is promoted")
        model.demo(BoardSnapshot())
        print("PASS: slow settings never block the main actor, preference I/O serializes, cancellation and failed saves preserve the live feed")
    }
}
