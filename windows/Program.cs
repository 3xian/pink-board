using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Media.Imaging;
using System.Windows.Threading;

namespace PinkBoard {
  internal static class Program {
    [STAThread]
    private static int Main(string[] args) {
      bool demo = args.Length == 1 && args[0] == "--demo";
      bool smoke = args.Length == 2 && args[0] == "--ui-smoke";
      if (args.Length != 0 && !demo && !smoke) return 2;
      var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
      var window = new BoardWindow(demo || smoke, smoke);
      using (var tray = new TrayHost(app, window, !smoke)) {
        bool checkedWindow = false;
        if (smoke) window.ContentRendered += delegate {
          if (checkedWindow) return;
          checkedWindow = true;
          try {
            window.Smoke(args[1]);
            tray.VerifyVisibilityLifecycle();
            tray.Quit();
          } catch (Exception e) {
            File.WriteAllText(args[1] + ".error", e.ToString());
            tray.Quit(1);
          }
        };
        return app.Run(window);
      }
    }
  }

  internal sealed class BoardWindow : Window {
    private static readonly Brush Shell = Ink(0x191B20), Card = Ink(0x22252C), Line = Ink(0x333741);
    private static readonly Brush TextInk = Ink(0xF0F1F4), Muted = Ink(0xA8AEBB);
    private static readonly Brush Thinking = Ink(0x8AB4F8);
    private static readonly Brush Done = Ink(0x226A53);
    private static readonly Brush MarkBack = Ink(0xA3A3A3);
    private const double StarSize = 16;
    private static readonly Brush StarFill = CreateStarFill();
    private static readonly Geometry Star = CreateStar();
    private readonly TranslateTransform sweep = new TranslateTransform(-1, 0);
    private readonly LinearGradientBrush active = new LinearGradientBrush(
      Color.FromRgb(0x34, 0x58, 0xB4), Color.FromRgb(0x34, 0x58, 0xB4), 0);
    private readonly StackPanel cards = new StackPanel();
    private readonly TextBlock footer = Label("", 11, Muted);
    private readonly ScrollViewer scroll;
    private readonly bool demo;
    private readonly bool smoke;
    private CancellationTokenSource subscription;
    private Profile savedProfile;
    private List<BoardTask> tasks = new List<BoardTask>();
    private bool hasSnapshot;
    private string notice = "Connect a server in Settings.";
    private int attempt;

    public BoardWindow(bool demoMode, bool smokeMode) {
      demo = demoMode;
      smoke = smokeMode;
      Title = "PinkBoard";
      Width = 344;
      Height = 150;
      WindowStyle = WindowStyle.None;
      WindowStartupLocation = WindowStartupLocation.Manual;
      ResizeMode = ResizeMode.NoResize;
      Background = Shell;
      Foreground = TextInk;
      FontFamily = new FontFamily("Segoe UI");
      Topmost = !smokeMode;
      ShowActivated = !smokeMode;
      ShowInTaskbar = false;
      UseLayoutRounding = true;
      Anchor(Height, false);

      var layout = new DockPanel();
      var header = new DockPanel { Height = 38, LastChildFill = true, Margin = new Thickness(10, 0, 8, 0) };
      DockPanel.SetDock(header, Dock.Top);
      header.Children.Add(IconButton("\uE8BB", "Hide", delegate { Close(); }));
      header.Children.Add(IconButton("\uE713", "Settings", delegate { Settings(); }));
      var identity = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
      var mark = new BoardMark { Width = 18, Height = 18, VerticalAlignment = VerticalAlignment.Center };
      identity.Children.Add(mark);
      var brand = Label("PinkBoard", 13, TextInk, FontWeights.SemiBold);
      brand.Margin = new Thickness(8, 0, 0, 0);
      identity.Children.Add(brand);
      header.Children.Add(identity);
      layout.Children.Add(header);

      var baseLine = new Border { Padding = new Thickness(12, 7, 12, 8), Child = footer };
      DockPanel.SetDock(baseLine, Dock.Bottom);
      layout.Children.Add(baseLine);
      scroll = new ScrollViewer {
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        Margin = new Thickness(8, 0, 8, 0), Content = cards, Focusable = false
      };
      layout.Children.Add(scroll);
      Content = new Border { Background = Shell, BorderBrush = Line, BorderThickness = new Thickness(1), Child = layout };

      InputBindings.Add(new KeyBinding(new ActionCommand(Settings), Key.OemComma, ModifierKeys.Control));
      active.GradientStops.Add(new GradientStop(Color.FromRgb(0x43, 0x69, 0xC9), 0.5));
      active.RelativeTransform = sweep;
      IsVisibleChanged += delegate { SyncFlow(); };
      SystemParameters.StaticPropertyChanged += MotionChanged;
      Closed += delegate {
        SystemParameters.StaticPropertyChanged -= MotionChanged;
        attempt++;
        if (subscription != null) subscription.Cancel();
      };
      Loaded += delegate {
        if (demo) {
          notice = "";
          Apply(Sample());
          return;
        }
        savedProfile = ProfileStore.Load();
        if (savedProfile != null) Connect(savedProfile, false);
        else Render(false);
      };
    }

    internal void Smoke(string output) {
      if (cards.Children.Count != 3 || !footer.Text.Contains("1 of 3 complete"))
        throw new InvalidOperationException("Demo data failed to reach the native view.");
      UpdateLayout();
      var bitmap = new RenderTargetBitmap((int)Math.Ceiling(Width), (int)Math.Ceiling(Height),
        96, 96, PixelFormats.Pbgra32);
      bitmap.Render((Visual)Content);
      var png = new PngBitmapEncoder();
      png.Frames.Add(BitmapFrame.Create(bitmap));
      using (var stream = File.Create(output)) png.Save(stream);
      var edge = Sample();
      edge[0].progress = 0;
      edge[0].current_step = new string('W', 100);
      edge[1].current_step = null;
      edge[1].progress = 0;
      Apply(edge);
      UpdateLayout();
      if (sweep.HasAnimatedProperties || scroll.ScrollableWidth != 0)
        throw new InvalidOperationException("Idle bars must fit without animating.");
      var overflow = new List<BoardTask>();
      for (int i = 0; i < 32; i++) overflow.Add(Sample()[0]);
      Apply(overflow);
      UpdateLayout();
      if (Height > SystemParameters.WorkArea.Height * 0.81 || scroll.ScrollableHeight <= 0)
        throw new InvalidOperationException("Large board did not cap height and scroll.");
      Apply(new List<BoardTask>());
      if (sweep.HasAnimatedProperties || cards.Children.Count != 1 || ((TextBlock)cards.Children[0]).Text != "No tasks yet.")
        throw new InvalidOperationException("Empty snapshot did not replace the previous rows.");
    }

    private static List<BoardTask> Sample() {
      return new List<BoardTask> {
        new BoardTask { id = "sample-1", content = "Validate the release candidate", progress = 68,
                        current_step = "Running integration tests", difficulty = "hard", model = "Astra 6.3", thinking_level = "High" },
        new BoardTask { id = "sample-2", content = "Polish the onboarding flow", progress = 35,
                        current_step = "Checking keyboard navigation", difficulty = "medium", model = "Astra 6.3" },
        new BoardTask { id = "sample-3", content = "Review API documentation", progress = 100,
                        current_step = "Examples verified", completed = true, difficulty = "easy", thinking_level = "High" }
      };
    }

    private async void Connect(Profile profile, bool save) {
      int generation = ++attempt;
      if (subscription != null) subscription.Cancel();
      subscription = new CancellationTokenSource();
      CancellationTokenSource current = subscription;
      CancellationToken cancel = current.Token;
      tasks.Clear();
      hasSnapshot = false;
      notice = "Connecting…";
      Topmost = profile.OnTop;
      Render();
      int delay = 1;
      while (!cancel.IsCancellationRequested && generation == attempt) {
        bool invalid = false;
        try {
          await Task.Run(() => Feed.Listen(profile, state => Dispatcher.Invoke(() => {
            if (generation != attempt || cancel.IsCancellationRequested) return;
            delay = 1;
            notice = "";
            if (save) {
              try {
                ProfileStore.Save(profile);
                savedProfile = profile;
              } catch (IOException) { notice = "Connected. Settings could not be saved."; }
                catch (UnauthorizedAccessException) { notice = "Connected. Settings could not be saved."; }
                catch (System.Security.Cryptography.CryptographicException) { notice = "Connected. Settings could not be saved."; }
              save = false;
            }
            Apply(state);
          }), cancel), cancel);
        } catch (RejectedCredentialsException) {
          if (generation == attempt) {
            tasks.Clear();
            hasSnapshot = false;
            notice = "Token rejected. Open Settings to reconnect.";
            Render();
          }
          current.Dispose();
          if (subscription == current) subscription = null;
          return;
        } catch (OperationCanceledException) { }
          catch (HttpRequestException) { }
          catch (InvalidDataException) { invalid = true; }
          catch (IOException) { }
          catch (ObjectDisposedException) { }
          catch (InvalidOperationException) { invalid = true; }
          catch (ArgumentException) { invalid = true; }
        if (generation != attempt || cancel.IsCancellationRequested) break;
        notice = invalid ? "Invalid feed. Retrying…" : "Disconnected. Retrying…";
        Render();
        try { await Task.Delay(TimeSpan.FromSeconds(delay), cancel); }
        catch (OperationCanceledException) { break; }
        delay = Math.Min(delay * 2, 30);
      }
      current.Dispose();
      if (subscription == current) subscription = null;
    }

    private void Apply(List<BoardTask> state) {
      tasks = state;
      hasSnapshot = true;
      Render();
    }

    private void Render(bool animate = true) {
      cards.Children.Clear();
      SyncFlow();
      int complete = 0;
      foreach (BoardTask task in tasks) {
        if (task.completed) complete++;
        cards.Children.Add(Row(task));
      }
      if (cards.Children.Count == 0) {
        var empty = Label(hasSnapshot ? "No tasks yet." : "No connection.", 13, Muted);
        empty.Margin = new Thickness(10, 15, 10, 15);
        cards.Children.Add(empty);
      }
      footer.Text = notice == "" ? complete + " of " + tasks.Count + " complete" : notice;
      cards.Measure(new Size(Width - 20 - SystemParameters.VerticalScrollBarWidth, double.PositiveInfinity));
      Anchor(Math.Min(cards.DesiredSize.Height + 77, SystemParameters.WorkArea.Height * 0.8), animate);
    }

    private void Anchor(double desired, bool animate) {
      Rect area = SystemParameters.WorkArea;
      const double offset = 15;
      Left = area.Right - Width - offset;
      double end = area.Bottom - desired - offset;
      bool effect = animate && !smoke && SystemParameters.ClientAreaAnimation && IsLoaded;
      double priorHeight = Height;
      double priorTop = Top;
      BeginAnimation(HeightProperty, null);
      BeginAnimation(TopProperty, null);
      Height = desired;
      Top = end;
      if (!effect || Math.Abs(priorHeight - desired) < 1) return;
      Animate(HeightProperty, priorHeight, desired);
      Animate(TopProperty, priorTop, end);
    }

    private void Animate(DependencyProperty property, double from, double to) {
      var effect = new DoubleAnimation(from, to, TimeSpan.FromMilliseconds(220)) {
        EasingFunction = new CubicEase { EasingMode = EasingMode.EaseOut }, FillBehavior = FillBehavior.Stop
      };
      BeginAnimation(property, effect, HandoffBehavior.SnapshotAndReplace);
    }

    private void MotionChanged(object sender, System.ComponentModel.PropertyChangedEventArgs e) {
      if (e.PropertyName == "ClientAreaAnimation") SyncFlow();
    }

    private void SyncFlow() {
      bool animate = IsVisible && SystemParameters.ClientAreaAnimation &&
        tasks.Exists(t => !t.completed && t.progress > 0);
      if (animate == sweep.HasAnimatedProperties) return;
      var motion = animate ? new DoubleAnimation(-1, 1, TimeSpan.FromSeconds(2.6)) {
        RepeatBehavior = RepeatBehavior.Forever
      } : null;
      if (motion != null) Timeline.SetDesiredFrameRate(motion, 30);
      sweep.BeginAnimation(TranslateTransform.XProperty, motion);
    }

    private Grid ProgressTrack(BoardTask task) {
      var track = new Grid { Height = 21, Margin = new Thickness(0, 7, 0, 6), ClipToBounds = true };
      var radius = new CornerRadius(5);
      track.Children.Add(new Border { Background = Line, CornerRadius = radius });
      if (task.progress > 0) {
        var fill = new Grid();
        fill.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(task.progress, GridUnitType.Star) });
        fill.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(100 - task.progress, GridUnitType.Star) });
        fill.Children.Add(new Border { Background = task.completed ? Done : active, CornerRadius = radius });
        track.Children.Add(fill);
      }
      var labels = new DockPanel { Margin = new Thickness(8, 0, 8, 0), VerticalAlignment = VerticalAlignment.Center };
      FrameworkElement status = task.completed ? (FrameworkElement)new TextBlock {
        Text = "\uE73E", FontFamily = new FontFamily("Segoe MDL2 Assets"), FontSize = 10,
        Foreground = Brushes.White, VerticalAlignment = VerticalAlignment.Center
      } : Label(task.progress.ToString(CultureInfo.InvariantCulture) + "%",
        11, Brushes.White, FontWeights.SemiBold);
      status.Margin = new Thickness(8, 0, 0, 0);
      DockPanel.SetDock(status, Dock.Right);
      labels.Children.Add(status);
      var step = Label(task.current_step ?? "", 11, Brushes.White, FontWeights.SemiBold);
      step.TextWrapping = TextWrapping.NoWrap;
      step.TextTrimming = TextTrimming.CharacterEllipsis;
      step.ToolTip = task.current_step;
      labels.Children.Add(step);
      track.Children.Add(labels);
      return track;
    }

    private Border Row(BoardTask task) {
      var body = new StackPanel();
      body.Children.Add(Label(task.content, 13, TextInk, FontWeights.Medium));
      body.Children.Add(ProgressTrack(task));
      int difficulty = task.difficulty == "hard" ? 3 : task.difficulty == "medium" ? 2 : 1;
      var details = new DockPanel();
      var stars = DifficultyStars(difficulty);
      DockPanel.SetDock(stars, Dock.Left);
      details.Children.Add(stars);
      var meta = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
      if (!string.IsNullOrWhiteSpace(task.model)) meta.Children.Add(Label(task.model, 11, Muted));
      if (!string.IsNullOrWhiteSpace(task.thinking_level)) {
        var thinking = Label(task.thinking_level, 11, Thinking);
        if (meta.Children.Count > 0) thinking.Margin = new Thickness(7, 0, 0, 0);
        meta.Children.Add(thinking);
      }
      details.Children.Add(meta);
      body.Children.Add(details);
      return new Border { Background = Card, BorderBrush = Line, BorderThickness = new Thickness(1),
        CornerRadius = new CornerRadius(9), Padding = new Thickness(10, 8, 10, 7),
        Margin = new Thickness(0, 0, 0, 5), Child = body };
    }

    private void Settings() {
      var state = savedProfile;
      var address = new TextBox { Background = Card, Foreground = TextInk, BorderBrush = Line, Text = state == null ? "http://127.0.0.1:8787" : state.Origin };
      var token = new PasswordBox { Background = Card, Foreground = TextInk, BorderBrush = Line, Password = state == null ? "" : state.Token };
      var top = new CheckBox { Content = "Always on Top", Foreground = TextInk, IsChecked = Topmost, Margin = new Thickness(0, 12, 0, 0) };
      var warning = Label("", 12, Muted);
      var fields = new StackPanel { Margin = new Thickness(15) };
      var connect = new Button { Content = "Save & Connect", Padding = new Thickness(10, 5, 10, 5),
        Margin = new Thickness(0, 12, 0, 0), IsDefault = true };
      var dialog = new Window { Title = "PinkBoard Settings", Owner = this, Width = 350, Background = Shell, Foreground = TextInk,
        SizeToContent = SizeToContent.Height, ResizeMode = ResizeMode.NoResize,
        WindowStartupLocation = WindowStartupLocation.CenterOwner, ShowInTaskbar = false, Topmost = Topmost, Content = fields };
      fields.Children.Add(Field("_Server URL", address));
      fields.Children.Add(Field("_Token", token));
      fields.Children.Add(top);
      fields.Children.Add(warning);
      fields.Children.Add(connect);
      Profile next = null;
      connect.Click += delegate {
        try {
          next = new Profile(address.Text, token.Password, top.IsChecked == true);
          if (state != null && next.Token == state.Token && next.Origin != state.Origin)
            throw new ArgumentException("Re-enter a different token for a different server.");
          dialog.DialogResult = true;
        } catch (ArgumentException e) { warning.Text = e.Message; }
      };
      address.TextChanged += delegate {
        if (state != null && !string.Equals(address.Text.Trim().TrimEnd('/'), state.Origin, StringComparison.OrdinalIgnoreCase)
            && token.Password == state.Token) token.Clear();
      };
      if (dialog.ShowDialog() == true && !demo) Connect(next, true);
    }

    private static FrameworkElement Field(string name, Control input) {
      var panel = new StackPanel { Margin = new Thickness(0, 0, 0, 6) };
      panel.Children.Add(new Label { Content = name, Target = input, Foreground = TextInk, Padding = new Thickness(0, 0, 0, 2) });
      input.Padding = new Thickness(5);
      panel.Children.Add(input);
      return panel;
    }

    private static Button IconButton(string glyph, string title, RoutedEventHandler click) {
      var border = new FrameworkElementFactory(typeof(Border));
      border.SetValue(Border.BackgroundProperty, new TemplateBindingExtension(Control.BackgroundProperty));
      border.SetValue(Border.CornerRadiusProperty, new CornerRadius(5));
      var presenter = new FrameworkElementFactory(typeof(ContentPresenter));
      presenter.SetValue(FrameworkElement.HorizontalAlignmentProperty, HorizontalAlignment.Center);
      presenter.SetValue(FrameworkElement.VerticalAlignmentProperty, VerticalAlignment.Center);
      border.AppendChild(presenter);
      var template = new ControlTemplate(typeof(Button)) { VisualTree = border };
      var hover = new Trigger { Property = UIElement.IsMouseOverProperty, Value = true };
      hover.Setters.Add(new Setter(Control.BackgroundProperty, Card));
      template.Triggers.Add(hover);
      var focus = new Trigger { Property = UIElement.IsKeyboardFocusedProperty, Value = true };
      focus.Setters.Add(new Setter(Control.BackgroundProperty, Line));
      template.Triggers.Add(focus);
      var button = new Button { Content = glyph, FontFamily = new FontFamily("Segoe MDL2 Assets"),
        FontSize = 12, Height = 25, Width = 26, Foreground = Muted, Background = Brushes.Transparent,
        ToolTip = title, Template = template };
      AutomationProperties.SetName(button, title);
      button.Click += click;
      DockPanel.SetDock(button, Dock.Right);
      return button;
    }

    private static FrameworkElement DifficultyStars(int count) {
      var stars = new Canvas { Width = 34, Height = StarSize, Margin = new Thickness(0, 0, 5, 0),
        VerticalAlignment = VerticalAlignment.Center };
      for (int i = 0; i < count; i++) {
        var star = new System.Windows.Shapes.Path {
          Width = StarSize, Height = StarSize, Data = Star, Fill = StarFill, Stroke = Shell, StrokeThickness = 1.8,
          StrokeLineJoin = PenLineJoin.Round, Stretch = Stretch.None
        };
        Canvas.SetLeft(star, i * 9);
        stars.Children.Add(star);
      }
      AutomationProperties.SetName(stars, "Difficulty " + count + " out of 3");
      return stars;
    }

    private static Brush CreateStarFill() {
      var fill = new LinearGradientBrush(Color.FromRgb(0xB8, 0xB8, 0xB8),
        Color.FromRgb(0x8C, 0x8C, 0x8C), 90);
      fill.Freeze();
      return fill;
    }

    private static Geometry CreateStar() {
      const double radius = StarSize / 2;
      var points = new Point[10];
      for (int i = 0; i < 10; i++) {
        double angle = i * Math.PI / 5 - Math.PI / 2;
        double r = i % 2 == 0 ? radius : radius * 0.49;
        points[i] = new Point(radius + r * Math.Cos(angle), radius + r * Math.Sin(angle));
      }
      var figure = new PathFigure { IsClosed = true, IsFilled = true,
        StartPoint = Soften(points[0], points[9]) };
      for (int i = 0; i < 10; i++) {
        Point vertex = points[i];
        figure.Segments.Add(new QuadraticBezierSegment(vertex,
          Soften(vertex, points[(i + 1) % 10]), true));
      }
      var geometry = new PathGeometry();
      geometry.Figures.Add(figure);
      geometry.Freeze();
      return geometry;
    }

    private static Point Soften(Point from, Point to) {
      return new Point(from.X + (to.X - from.X) * 0.12, from.Y + (to.Y - from.Y) * 0.12);
    }

    private static void DrawCheck(DrawingContext context, Pen pen, double unit, params double[] coords) {
      var geometry = new StreamGeometry();
      using (var sink = geometry.Open()) {
        sink.BeginFigure(new Point(coords[0] * unit, coords[1] * unit), false, false);
        for (int i = 2; i < coords.Length; i += 2)
          sink.LineTo(new Point(coords[i] * unit, coords[i + 1] * unit), true, true);
      }
      geometry.Freeze();
      context.DrawGeometry(null, pen, geometry);
    }

    private static Pen RoundPen(Brush brush, double thickness) {
      var pen = new Pen(brush, thickness) {
        StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round, LineJoin = PenLineJoin.Round
      };
      pen.Freeze();
      return pen;
    }

    private sealed class BoardMark : FrameworkElement {
      protected override void OnRender(DrawingContext context) {
        double unit = Math.Min(ActualWidth, ActualHeight) / 64;
        if (unit <= 0) return;
        DrawCheck(context, RoundPen(MarkBack, unit * 9), unit, 9, 31, 20, 42, 44, 14);
        DrawCheck(context, RoundPen(Shell, unit * 15), unit, 23, 38, 34, 49, 55, 24);
        DrawCheck(context, RoundPen(TextInk, unit * 10), unit, 23, 38, 34, 49, 55, 24);
      }
    }

    private static TextBlock Label(string text, double size, Brush brush, FontWeight? weight = null) {
      return new TextBlock { Text = text, Foreground = brush, FontSize = size,
        FontWeight = weight ?? FontWeights.Normal, TextWrapping = TextWrapping.Wrap };
    }

    private static Brush Ink(int rgb) {
      var brush = new SolidColorBrush(Color.FromRgb((byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb));
      brush.Freeze();
      return brush;
    }

    private sealed class ActionCommand : ICommand {
      private readonly Action run;
      public ActionCommand(Action action) { run = action; }
      public bool CanExecute(object arg) { return true; }
      public void Execute(object arg) { run(); }
      public event EventHandler CanExecuteChanged { add { } remove { } }
    }
  }
}
