import Foundation
import Combine

@MainActor
final class BoardModel: ObservableObject {
    @Published private(set) var snapshot = BoardSnapshot()
    @Published private(set) var status = "Set up"
    @Published private(set) var settingsError: String?
    @Published private(set) var verifying = false
    @Published private(set) var saving = false
    @Published private(set) var loadingConnection = false
    @Published private(set) var selectedAddress: String?
    var live: Bool { status.isEmpty }
    let settings: SettingsWorker
    private(set) var usesEnvironmentOverride = false
    private var startup: Task<Void, Never>?
    private var subscription: Task<Void, Never>?
    private var verification: Task<Void, Never>?
    private var verificationGeneration = 0
    private var replyAfterSave: (@MainActor () -> Void)?

    init(store: any SettingsBackend = SettingsStore.desktop) { settings = SettingsWorker(store) }

    func start(environment: [String: String] = [:]) {
        startup?.cancel()
        loadingConnection = true
        usesEnvironmentOverride = SettingsStore.hasOverride(environment)
        startup = Task { [weak self, settings] in
            let loaded = await settings.load(environment: environment)
            guard !Task.isCancelled, let self else { return }
            self.startup = nil
            switch loaded.result {
            case .success(let saved):
                self.selectedAddress = loaded.address ?? (self.usesEnvironmentOverride ? "" : nil)
                if let saved { self.follow(saved) }
            case .failure(let failure):
                // No unresolved or corrupt origin may silently fall back to a
                // different host for a token the user supplies.
                self.selectedAddress = loaded.address ?? ""
                self.status = failure.rawValue
            }
            self.loadingConnection = false
        }
    }

    func demo(_ board: BoardSnapshot) {
        guard cancelVerification() else { return }
        startup?.cancel()
        loadingConnection = false
        subscription?.cancel()
        snapshot = board
        status = ""
    }

    @discardableResult func cancelVerification() -> Bool {
        // Settle an already authorized persistence operation. Security.framework
        // does not offer a cancellation API once it starts changing Keychain.
        guard !saving else { return false }
        verificationGeneration &+= 1
        verification?.cancel()
        finishVerification()
        settingsError = nil
        return true
    }

    // Wait only for an authorized write already in flight; all earlier
    // verification is cancelled before allowing normal application termination.
    func prepareToTerminate(afterSave: @escaping @MainActor () -> Void) -> Bool {
        if cancelVerification() {
            startup?.cancel()
            return true
        }
        replyAfterSave = afterSave
        return false
    }

    func configure(address: String, token: String, success: @escaping () -> Void) {
        guard !loadingConnection, cancelVerification() else { return }
        guard let origin = BoardOrigin(address) else {
            settingsError = "Use an HTTPS origin without a path, or HTTP on loopback."; return
        }
        let token = token.trimmingCharacters(in: .whitespacesAndNewlines)
        guard BoardCredentials.validToken(token) else {
            settingsError = "Use 1–512 printable ASCII characters without spaces."; return
        }
        let next = BoardCredentials(origin: origin, token: token)
        let generation = verificationGeneration
        let shouldSave = !usesEnvironmentOverride
        verifying = true
        verification = Task { [weak self, settings] in
            do {
                let initial = try await BoardFeed.verify(next)
                try Task.checkCancellation()
                guard self?.verificationGeneration == generation else { return }
                if shouldSave {
                    self?.saving = true
                    try await settings.save(next)
                }
                try Task.checkCancellation()
                guard let self, self.verificationGeneration == generation else { return }
                self.startup?.cancel()
                self.follow(next, initial: initial)
                self.finishVerification()
                success()
            } catch {
                guard !Task.isCancelled, let self, self.verificationGeneration == generation else { return }
                self.finishVerification()
                self.settingsError = (error as? FeedFailure ?? .offline).rawValue
            }
        }
    }

    private func finishVerification() {
        verification = nil
        saving = false
        verifying = false
        if let reply = replyAfterSave {
            replyAfterSave = nil
            // Return to AppKit after this completion turn so window teardown
            // cannot race the model's final save result or callback.
            DispatchQueue.main.async { reply() }
        }
    }

    private func follow(_ credentials: BoardCredentials, initial: BoardSnapshot? = nil) {
        subscription?.cancel()
        selectedAddress = credentials.origin.baseAddress
        snapshot = initial ?? BoardSnapshot()
        status = initial == nil ? "Connecting" : ""
        subscription = Task { [weak self] in
            var delay: UInt64 = 1
            while !Task.isCancelled {
                do {
                    try await BoardFeed.read(credentials) { [weak self] update in
                        try await self?.accept(update)
                    }
                } catch {
                    guard !Task.isCancelled, let self else { return }
                    let failure = error as? FeedFailure ?? .offline
                    if self.live { delay = 1 }
                    self.status = failure.rawValue
                    if failure == .rejected {
                        self.snapshot = BoardSnapshot()
                        return
                    }
                }
                do { try await Task.sleep(nanoseconds: delay * 1_000_000_000) } catch { return }
                delay = min(delay * 2, 30)
            }
        }
    }

    private func accept(_ board: BoardSnapshot) throws {
        // Runs on the main actor. A cancelled, superseded subscription cannot publish to the UI.
        try Task.checkCancellation()
        snapshot = board
        status = ""
    }

    deinit {
        startup?.cancel()
        subscription?.cancel()
        verification?.cancel()
    }
}
