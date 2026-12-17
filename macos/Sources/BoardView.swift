import AppKit
import SwiftUI

private enum Ink {
    static let panel = Color(white: 0.101)
    static let footer = Color(white: 0.12)
    static let primary = Color(white: 0.93)
    static let muted = Color(white: 0.67)
    static let track = Color(white: 0.22)
    static let active = Color(red: 0.24, green: 0.38, blue: 0.71)
    static let complete = Color(red: 0.26, green: 0.45, blue: 0.37)
}

// Draw the two official checkmark paths directly so the compact header needs
// no asset-catalog lookup and remains sharp at all backing scales.
private struct BoardMark: View {
    private struct Check: Shape {
        let front: Bool
        func path(in rect: CGRect) -> Path {
            let source: [(CGFloat, CGFloat)] = front ? [(23, 38), (34, 49), (55, 24)] :
                                                       [(9, 31), (20, 42), (44, 14)]
            func point(_ p: (CGFloat, CGFloat)) -> CGPoint {
                CGPoint(x: rect.minX + p.0 * rect.width / 64, y: rect.minY + p.1 * rect.height / 64)
            }
            var path = Path()
            path.move(to: point(source[0]))
            for vertex in source.dropFirst() { path.addLine(to: point(vertex)) }
            return path
        }
    }

    var body: some View {
        GeometryReader { proxy in
            let unit = min(proxy.size.width, proxy.size.height) / 64
            ZStack {
                Check(front: false).stroke(Color(white: 0.64),
                    style: StrokeStyle(lineWidth: unit * 9, lineCap: .round, lineJoin: .round))
                Check(front: true).stroke(Ink.panel,
                    style: StrokeStyle(lineWidth: unit * 15, lineCap: .round, lineJoin: .round))
                Check(front: true).stroke(Ink.primary,
                    style: StrokeStyle(lineWidth: unit * 10, lineCap: .round, lineJoin: .round))
            }
        }
    }
}

private struct MeasuredHeight: PreferenceKey {
    static let defaultValue: CGFloat = 0
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) {
        value = max(value, nextValue())
    }
}

// Drag only the masthead. Controls and rows keep normal mouse behavior.
private struct DragHandle: NSViewRepresentable {
    final class Handle: NSView {
        override func mouseDown(with event: NSEvent) { window?.performDrag(with: event) }
        override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
    }

    func makeNSView(context: Context) -> Handle { Handle() }
    func updateNSView(_ view: Handle, context: Context) {}
}

// Use Core Animation, rather than recomputing every SwiftUI row each frame.
private struct Shimmer: NSViewRepresentable {
    final class LayerView: NSView {
        let band = CAGradientLayer()
        private var requested = false
        private var lastWidth: CGFloat = -1
        override var isFlipped: Bool { true }
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override init(frame: NSRect) {
            super.init(frame: frame)
            wantsLayer = true
            layer?.masksToBounds = true
            band.colors = [NSColor.white.withAlphaComponent(0).cgColor,
                           NSColor.white.withAlphaComponent(0.16).cgColor,
                           NSColor.white.withAlphaComponent(0).cgColor]
            band.startPoint = CGPoint(x: 0, y: 0.5)
            band.endPoint = CGPoint(x: 1, y: 0.5)
            layer?.addSublayer(band)
        }
        required init?(coder: NSCoder) { nil }

        func update(_ moving: Bool) {
            if requested != moving {
                requested = moving
                refresh()
            }
        }
        override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); refresh() }
        override func layout() { super.layout(); refresh() }
        private func refresh() {
            guard requested, window != nil, bounds.width > 1, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
                band.removeAnimation(forKey: "flow")
                band.isHidden = true
                lastWidth = -1
                return
            }
            let width = bounds.width, stripe = max(6, min(65, width * 0.65))
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            band.isHidden = false
            band.frame = CGRect(x: -stripe, y: 0, width: stripe, height: bounds.height)
            CATransaction.commit()
            guard abs(lastWidth - width) > 0.5 || band.animation(forKey: "flow") == nil else { return }
            lastWidth = width
            let slide = CABasicAnimation(keyPath: "transform.translation.x")
            slide.fromValue = 0
            slide.toValue = width + stripe
            slide.duration = 2.6
            slide.repeatCount = .infinity
            slide.timingFunction = CAMediaTimingFunction(name: .linear)
            band.add(slide, forKey: "flow")
        }
    }

    let active: Bool
    func makeNSView(context: Context) -> LayerView { LayerView(frame: .zero) }
    func updateNSView(_ view: LayerView, context: Context) { view.update(active) }
}

struct BoardView: View {
    @ObservedObject var board: BoardModel
    @ObservedObject var display: DisplayState
    let measured: (CGFloat) -> Void
    let settings: () -> Void
    let hide: () -> Void

    var body: some View {
        let tasks = board.snapshot.tasks
        let done = tasks.filter(\.completed).count
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                BoardMark().frame(width: 18, height: 18)
                    .accessibilityHidden(true)
                Text("PinkBoard").font(.system(size: 14, weight: .semibold))
                Spacer(minLength: 2)
                if !board.live {
                    HStack(spacing: 5) {
                        Circle().strokeBorder(Ink.muted, lineWidth: 1).frame(width: 5, height: 5)
                        Text(board.status).lineLimit(1).font(.system(size: 10))
                    }.foregroundColor(Ink.muted)
                }
            }
            .padding(.leading, 14).padding(.trailing, 6)
            .overlay(DragHandle().accessibilityHidden(true))
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(alignment: .trailing) { EmptyView() }
            .padding(.trailing, 62)
            .frame(height: 38)
            .overlay(alignment: .trailing) {
                HStack(spacing: 3) {
                    iconButton("gearshape", "Settings", action: settings)
                    iconButton("xmark", "Hide board", action: hide)
                }.padding(.trailing, 9)
            }

            ScrollView(.vertical) {
                VStack(spacing: 0) {
                    if tasks.isEmpty {
                        VStack(spacing: 6) {
                            Text(board.live ? "Nothing in the queue" : board.status)
                                .font(.system(size: 13, weight: .semibold))
                            Text(board.live ? "Tasks appear when your agent reports them." : "Open Settings to check your connection.")
                                .font(.system(size: 11)).foregroundColor(Ink.muted)
                        }.frame(maxWidth: .infinity, minHeight: 75)
                    } else {
                        ForEach(Array(tasks.enumerated()), id: \.element.id) { index, task in
                            TaskRow(index: index, task: task, live: board.live && display.visible)
                        }
                    }
                }
                .padding(.horizontal, 16)
                .frame(maxWidth: .infinity)
                .background(GeometryReader { geometry in
                    Color.clear.preference(key: MeasuredHeight.self, value: geometry.size.height)
                })
            }
            .accessibilityLabel("Tasks")
            .onPreferenceChange(MeasuredHeight.self) { height in
                guard height.isFinite, height > 0 else { return }
                DispatchQueue.main.async { measured(height + 69) }
            }
            HStack {
                Text(!board.live && !tasks.isEmpty ? "Last known progress" :
                        (tasks.isEmpty ? "Board empty" : (tasks.count == done ? "All tasks complete" : "\(tasks.count - done) in progress")))
                Spacer()
                Text("\(done)/\(tasks.count) COMPLETE").font(.system(size: 10, design: .monospaced))
            }
            .padding(.horizontal, 16).frame(height: 31).background(Ink.footer)
            .font(.system(size: 11)).foregroundColor(Ink.muted)
        }
        .foregroundColor(Ink.primary).background(Ink.panel)
        .clipShape(RoundedRectangle(cornerRadius: 11, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 11, style: .continuous)
            .strokeBorder(Color.white.opacity(0.15), lineWidth: 1).allowsHitTesting(false))
        .preferredColorScheme(.dark)
    }

    private func iconButton(_ image: String, _ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: image).font(.system(size: 12, weight: .medium))
                .frame(width: 22, height: 24).contentShape(Rectangle())
        }.buttonStyle(.plain).accessibilityLabel(label).help(label)
    }
}

private struct DifficultyStars: View {
    let difficulty: BoardTask.Difficulty

    var body: some View {
        HStack(spacing: -3) {
            ForEach(0..<difficulty.stars, id: \.self) { index in
                ZStack {
                    RoundedStar().stroke(Ink.panel, style: StrokeStyle(lineWidth: 1.8, lineJoin: .round))
                    RoundedStar().fill(LinearGradient(colors: [Color(white: 0.72), Color(white: 0.55)],
                                                     startPoint: .top, endPoint: .bottom))
                }
                .frame(width: 12, height: 12)
                .zIndex(Double(index))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Difficulty: \(difficulty.rawValue)")
    }
}

private struct RoundedStar: Shape {
    func path(in rect: CGRect) -> Path {
        let radius = min(rect.width, rect.height) / 2
        let points = (0..<10).map { index in
            let angle = Double(index) * .pi / 5 - .pi / 2
            let r = index.isMultiple(of: 2) ? radius : radius * 0.49
            return CGPoint(x: rect.midX + r * cos(angle), y: rect.midY + r * sin(angle))
        }
        func soften(_ from: CGPoint, toward to: CGPoint) -> CGPoint {
            CGPoint(x: from.x + (to.x - from.x) * 0.12, y: from.y + (to.y - from.y) * 0.12)
        }
        var path = Path()
        for i in points.indices {
            let vertex = points[i]
            let before = soften(vertex, toward: points[(i + 9) % 10])
            let after = soften(vertex, toward: points[(i + 1) % 10])
            if i == 0 { path.move(to: before) } else { path.addLine(to: before) }
            path.addQuadCurve(to: after, control: vertex)
        }
        path.closeSubpath()
        return path
    }
}

private struct TaskRow: View {
    let index: Int
    let task: BoardTask
    let live: Bool
    @Environment(\.accessibilityReduceMotion) private var reducedMotion
    var body: some View {
        HStack(alignment: .top, spacing: 9) {
            Text("\(index + 1)")
                .font(.system(size: 10, weight: .medium, design: .monospaced)).foregroundColor(Ink.muted)
                .lineLimit(1).minimumScaleFactor(0.78)
                .frame(width: 22, height: 22)
                .background(Circle().fill(Ink.track))
            VStack(alignment: .leading, spacing: 4) {
                Text(task.content).font(.system(size: 13, weight: .medium))
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                if !task.attribution.isEmpty {
                    Text(task.attribution).font(.system(size: 10.5)).foregroundColor(Ink.muted)
                        .fixedSize(horizontal: false, vertical: true)
                }
                HStack(spacing: 5) {
                    DifficultyStars(difficulty: task.difficulty)
                        .frame(width: 30, alignment: .leading)
                    GeometryReader { proxy in
                        let width = proxy.size.width * CGFloat(task.progress) / 100
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 4).fill(Ink.track)
                            RoundedRectangle(cornerRadius: 4).fill(task.completed ? Ink.complete : Ink.active)
                                .overlay {
                                    if live, !reducedMotion, !task.completed, width > 0 {
                                        Shimmer(active: true).clipShape(RoundedRectangle(cornerRadius: 4))
                                            .allowsHitTesting(false).accessibilityHidden(true)
                                    }
                                }
                                .frame(width: width)
                            HStack(spacing: 6) {
                                if let step = task.currentStep { Text(step).lineLimit(1).truncationMode(.tail) }
                                Spacer(minLength: 0)
                                if task.completed {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 10, weight: .semibold))
                                        .accessibilityHidden(true)
                                } else {
                                    Text("\(task.progress)%").monospacedDigit().fixedSize()
                                }
                            }
                            .font(.system(size: 10.5, weight: .semibold)).padding(.horizontal, 7)
                        }
                    }
                    .frame(height: 21).accessibilityElement(children: .ignore)
                    .accessibilityLabel(task.currentStep ?? "Task progress")
                    .accessibilityValue(task.completed ? "Complete" : "\(task.progress) percent")
                    .help(task.currentStep ?? "\(task.progress)%")
                }
            }
        }.padding(.vertical, 8)
    }
}

@MainActor final class SettingsForm: ObservableObject {
    @Published var enteredAddress: String?
    @Published var token = ""
    @Published var settingLevel = false
    @Published var windowError = false
}

struct SettingsView: View {
    @ObservedObject var board: BoardModel
    @ObservedObject var display: DisplayState
    @ObservedObject var form: SettingsForm
    let demo: Bool
    let setLevel: (Bool) async -> Bool
    let close: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 13) {
            Text("Connection").font(.system(size: 17, weight: .semibold))
            Text(connectionHint)
                .font(.callout).foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
            VStack(alignment: .leading, spacing: 5) {
                Text("Server address").font(.caption)
                TextField("https://board.faweisi.com", text: Binding(get: { address }, set: {
                    form.enteredAddress = $0
                })).accessibilityLabel("Server address")
                Text("Board token").font(.caption).padding(.top, 4)
                SecureField("Enter token", text: $form.token).accessibilityLabel("Board token")
            }.disabled(demo || board.loadingConnection || board.verifying)
            Toggle("Always on Top", isOn: Binding(get: { display.pinned }, set: { value in
                form.settingLevel = true
                Task {
                    form.windowError = !(await setLevel(value))
                    form.settingLevel = false
                }
            })).disabled(form.settingLevel)
            if form.windowError {
                Text("Window preference couldn’t be saved.").font(.caption).foregroundColor(.secondary)
            }
            if let error = board.settingsError {
                Text(error).font(.caption).foregroundColor(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Cancel", action: close).keyboardShortcut(.cancelAction).disabled(board.saving)
                Button(board.saving ? "Saving…" : (board.verifying ? "Connecting…" : "Save & Connect")) {
                    board.configure(address: address, token: form.token, success: close)
                }
                .keyboardShortcut(.defaultAction).disabled(demo || board.loadingConnection || board.verifying)
            }
        }
        .padding(20).frame(width: 350)
    }

    // Derive the untouched form from current startup state, rather than
    // retaining a stale default if settings were opened while loading.
    private var address: String {
        form.enteredAddress ?? (demo ? nil : board.selectedAddress) ?? "https://board.faweisi.com"
    }

    private var connectionHint: String {
        if demo { return "Demo uses sample tasks. Relaunch without --demo to connect." }
        if board.loadingConnection { return "Loading saved connection settings…" }
        if board.usesEnvironmentOverride { return "Environment override. Changes apply to this session only." }
        return "The token is saved to Keychain only after connecting."
    }
}
