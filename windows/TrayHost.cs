using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Windows;
using Point = System.Drawing.Point;
using Forms = System.Windows.Forms;

namespace PinkBoard {
  internal sealed class TrayHost : IDisposable {
    private readonly Application app;
    private readonly BoardWindow board;
    private readonly bool activate;
    private readonly Icon glyph;
    private readonly Forms.NotifyIcon icon;
    private readonly Forms.ContextMenuStrip menu;
    private readonly Forms.ToolStripMenuItem toggle;
    private bool exiting;

    public TrayHost(Application app, BoardWindow board, bool activate = true) {
      this.app = app;
      this.board = board;
      this.activate = activate;
      glyph = CreateIcon();
      menu = new Forms.ContextMenuStrip();
      toggle = new Forms.ToolStripMenuItem("Open PinkBoard", null, delegate { Toggle(); });
      var quit = new Forms.ToolStripMenuItem("Quit PinkBoard", null, delegate { Quit(); });
      menu.Items.Add(toggle);
      menu.Items.Add(quit);
      menu.Opening += delegate { UpdateMenu(); };
      icon = new Forms.NotifyIcon { Text = "PinkBoard", Icon = glyph, ContextMenuStrip = menu };
      icon.MouseClick += delegate(object sender, Forms.MouseEventArgs args) {
        if (args.Button == Forms.MouseButtons.Left) Toggle();
      };
      board.Closing += HideOnClose;
      app.SessionEnding += SessionEnding;
      icon.Visible = true;
    }

    private Window OpenDialog() {
      foreach (Window dialog in board.OwnedWindows)
        if (dialog.IsVisible) return dialog;
      return null;
    }

    private void UpdateMenu() {
      toggle.Text = board.IsVisible && OpenDialog() == null ? "Hide PinkBoard" : "Open PinkBoard";
    }

    internal void Toggle() {
      if (exiting) return;
      Window dialog = OpenDialog();
      if (dialog != null) {
        if (activate) dialog.Activate();
      } else if (board.IsVisible) {
        board.Hide();
      } else {
        board.Show();
        if (activate) board.Activate();
      }
      UpdateMenu();
    }

    internal void Quit(int exitCode = 0) {
      exiting = true;
      icon.Visible = false;
      app.Shutdown(exitCode);
    }

    private void HideOnClose(object sender, CancelEventArgs args) {
      if (exiting) return;
      args.Cancel = true;
      board.Dispatcher.BeginInvoke(new Action(() => {
        if (!exiting && OpenDialog() == null) board.Hide();
        UpdateMenu();
      }));
    }

    private void SessionEnding(object sender, SessionEndingCancelEventArgs args) {
      exiting = true;
    }

    public void Dispose() {
      board.Closing -= HideOnClose;
      app.SessionEnding -= SessionEnding;
      icon.Visible = false;
      icon.Dispose();
      menu.Dispose();
      glyph.Dispose();
    }

    internal void VerifyVisibilityLifecycle() {
      if (!icon.Visible || board.ShowInTaskbar || !board.IsVisible)
        throw new InvalidOperationException("The tray icon or initial board visibility is wrong.");
      board.Close();
      board.Dispatcher.Invoke(new Action(() => {}), System.Windows.Threading.DispatcherPriority.Background);
      if (board.IsVisible || !icon.Visible || toggle.Text != "Open PinkBoard")
        throw new InvalidOperationException("Closing must hide the board, not stop the tray.");
      Toggle();
      if (!board.IsVisible || board.ShowInTaskbar || toggle.Text != "Hide PinkBoard")
        throw new InvalidOperationException("The tray did not restore the board.");
      Toggle();
      if (board.IsVisible || toggle.Text != "Open PinkBoard")
        throw new InvalidOperationException("The tray did not hide the board.");
    }

    private static Icon CreateIcon() {
      using (var bitmap = new Bitmap(32, 32, PixelFormat.Format32bppArgb))
      using (var gfx = Graphics.FromImage(bitmap))
      using (var background = new SolidBrush(Color.FromArgb(32, 34, 40)))
      using (var rim = new Pen(Color.FromArgb(140, 147, 159), 1))
      using (var first = Stroke(Color.FromArgb(151, 158, 175)))
      using (var second = Stroke(Color.FromArgb(248, 249, 252)))
      using (var shape = new GraphicsPath()) {
        gfx.SmoothingMode = SmoothingMode.AntiAlias;
        shape.AddArc(2, 2, 12, 12, 180, 90);
        shape.AddArc(18, 2, 12, 12, 270, 90);
        shape.AddArc(18, 18, 12, 12, 0, 90);
        shape.AddArc(2, 18, 12, 12, 90, 90);
        shape.CloseFigure();
        gfx.FillPath(background, shape);
        gfx.DrawPath(rim, shape);
        gfx.DrawLines(first, new[] { new Point(7, 15), new Point(11, 19), new Point(20, 10) });
        gfx.DrawLines(second, new[] { new Point(13, 18), new Point(17, 22), new Point(25, 13) });
        IntPtr handle = bitmap.GetHicon();
        try { return (Icon)Icon.FromHandle(handle).Clone(); }
        finally { DestroyIcon(handle); }
      }
    }

    private static Pen Stroke(Color color) {
      return new Pen(color, 2.5f) {
        StartCap = LineCap.Round, EndCap = LineCap.Round, LineJoin = LineJoin.Round
      };
    }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool DestroyIcon(IntPtr handle);
  }
}
