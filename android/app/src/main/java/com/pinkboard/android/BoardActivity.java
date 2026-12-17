package com.pinkboard.android;

import android.app.Activity;
import android.app.AlertDialog;
import android.graphics.Insets;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.os.Build;
import android.os.Bundle;
import android.text.InputType;
import android.text.TextUtils;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowManager;
import android.widget.BaseAdapter;
import android.widget.Button;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import java.util.Collections;
import java.util.List;

import static android.view.ViewGroup.LayoutParams.MATCH_PARENT;
import static android.view.ViewGroup.LayoutParams.WRAP_CONTENT;

public final class BoardActivity extends Activity {
    private static final int WHITE = 0xFFF4F5F7, MUTED = 0xFFB1B5C0;
    private final Rows rows = new Rows();
    private TextView status;
    private ProfileStore store;
    private Feed.Profile saved, profile;
    private Feed feed;
    private int generation;
    private boolean active;
    private AlertDialog editor;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        store = new ProfileStore(this);
        profile = saved = store.load();
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        if (Build.VERSION.SDK_INT >= 30) {
            root.setOnApplyWindowInsetsListener((view, insets) -> {
                Insets bars = insets.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom);
                return insets;
            });
        }
        LinearLayout header = new LinearLayout(this);
        header.setGravity(Gravity.CENTER_VERTICAL);
        header.setPadding(dp(18), dp(8), dp(10), dp(8));
        ImageView mark = new ImageView(this);
        mark.setImageResource(R.drawable.mark);
        header.addView(mark, dp(32), dp(32));
        TextView title = label(19, WHITE);
        title.setText(R.string.app_name);
        title.setPadding(dp(8), 0, 0, 0);
        header.addView(title, flexible());
        Button settings = new Button(this, null, android.R.attr.borderlessButtonStyle);
        settings.setAllCaps(false);
        settings.setText(R.string.settings);
        settings.setTextColor(MUTED);
        settings.setOnClickListener(v -> settings());
        header.addView(settings);
        root.addView(header);

        ListView list = new ListView(this);
        list.setDivider(null);
        list.setDividerHeight(dp(10));
        list.setSelector(android.R.color.transparent);
        list.setPadding(dp(14), 0, dp(14), dp(6));
        list.setAdapter(rows);
        root.addView(list, new LinearLayout.LayoutParams(MATCH_PARENT, 0, 1));
        status = label(13, MUTED);
        status.setGravity(Gravity.CENTER);
        status.setPadding(dp(18), dp(12), dp(18), dp(16));
        root.addView(status, MATCH_PARENT, WRAP_CONTENT);
        setContentView(root);
        if (profile == null) settings();
    }

    @Override protected void onStart() {
        super.onStart();
        active = true;
        connect();
    }

    @Override protected void onStop() {
        active = false;
        disconnect();
        super.onStop();
    }

    @Override protected void onDestroy() {
        if (editor != null) editor.dismiss();
        super.onDestroy();
    }

    private void disconnect() {
        generation++;
        if (feed != null) feed.stop();
        feed = null;
    }

    private void connect() {
        disconnect();
        if (!active) return;
        if (profile == null) {
            status.setText(R.string.open_settings);
            return;
        }
        status.setText(R.string.connecting);
        int session = generation;
        feed = new Feed(profile, tasks -> runOnUiThread(() -> {
            if (session != generation) return;
            if (profile != saved) {
                if (store.save(profile)) saved = profile;
                else Toast.makeText(this, "Connected but could not save credentials.", Toast.LENGTH_LONG).show();
            }
            rows.show(tasks);
            long completed = tasks.stream().filter(t -> t.progress == 100).count();
            status.setText(tasks.isEmpty() ? "No tasks yet" : completed + " of " + tasks.size() + " completed");
        }), message -> runOnUiThread(() -> {
            if (session == generation) status.setText(message);
        }));
        feed.start();
    }

    private void switchBoard(Feed.Profile next) {
        profile = next;
        rows.show(Collections.emptyList());
        connect();
    }

    private void settings() {
        LinearLayout form = new LinearLayout(this);
        form.setOrientation(LinearLayout.VERTICAL);
        form.setPadding(dp(20), dp(10), dp(20), dp(6));
        form.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS);
        EditText server = field(form, "Server", "https://board.example.com", InputType.TYPE_TEXT_VARIATION_URI);
        if (profile != null) server.setText(profile.origin);
        EditText token = field(form, "Token", saved == null ? "Board token" : "Leave blank for saved server",
                InputType.TYPE_TEXT_VARIATION_PASSWORD);
        ScrollView pane = new ScrollView(this);
        pane.addView(form);
        AlertDialog.Builder dialog = new AlertDialog.Builder(this)
                .setTitle("Connection").setView(pane)
                .setPositiveButton("Save & Connect", null).setNegativeButton("Cancel", null);
        if (profile != null) dialog.setNeutralButton("Forget", (d, which) -> {
            store.forget();
            saved = null;
            switchBoard(null);
        });
        editor = dialog.create();
        editor.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        editor.show();
        editor.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener(v -> {
            String origin = server.getText().toString().trim();
            String secret = token.getText().toString().trim();
            if (secret.isEmpty() && saved != null && origin.equals(saved.origin)) secret = saved.token;
            if (!secret.matches("[!-~]{1,4096}")) {
                token.setError("Enter the token for this server.");
                return;
            }
            try {
                Feed.Profile next = new Feed.Profile(origin, secret, BuildConfig.DEBUG);
                editor.dismiss();
                switchBoard(next);
            } catch (IllegalArgumentException invalid) {
                server.setError("Enter an HTTPS origin without a path.");
            }
        });
    }

    private EditText field(LinearLayout form, String name, String hint, int variation) {
        TextView caption = label(13, MUTED);
        caption.setText(name);
        caption.setPadding(dp(4), dp(10), 0, 0);
        form.addView(caption);
        EditText input = new EditText(this);
        input.setHint(hint);
        input.setSingleLine();
        input.setTextSize(15);
        input.setSaveEnabled(false);
        input.setInputType(InputType.TYPE_CLASS_TEXT | variation);
        form.addView(input, MATCH_PARENT, WRAP_CONTENT);
        return input;
    }

    private LinearLayout.LayoutParams flexible() { return new LinearLayout.LayoutParams(0, WRAP_CONTENT, 1); }
    private int dp(int value) { return Math.round(value * getResources().getDisplayMetrics().density); }
    private TextView label(int size, int color) {
        TextView label = new TextView(this);
        label.setTextColor(color);
        label.setTextSize(size);
        label.setTypeface(Typeface.create("sans-serif-medium", Typeface.NORMAL));
        return label;
    }

    private final class Rows extends BaseAdapter {
        private List<Board> tasks = Collections.emptyList();
        void show(List<Board> next) { tasks = next; notifyDataSetChanged(); }
        public int getCount() { return tasks.size(); }
        public Board getItem(int position) { return tasks.get(position); }
        public long getItemId(int position) { return position; }
        @Override public boolean isEnabled(int position) { return false; }
        @Override public boolean areAllItemsEnabled() { return false; }
        public View getView(int position, View recycled, ViewGroup parent) {
            Card card = recycled == null ? new Card() : (Card) recycled;
            card.bind(getItem(position));
            return card;
        }
    }

    private final class Card extends LinearLayout {
        private final TextView title = label(16, WHITE), stars = label(13, MUTED), meta = label(12, MUTED);
        private final StepBar bar = new StepBar(BoardActivity.this);
        Card() {
            super(BoardActivity.this);
            setOrientation(VERTICAL);
            setPadding(dp(15), dp(13), dp(15), dp(15));
            GradientDrawable background = new GradientDrawable();
            background.setColor(0xFF202329);
            background.setCornerRadius(dp(17));
            setBackground(background);
            LinearLayout line = new LinearLayout(getContext());
            title.setMaxLines(3);
            title.setEllipsize(TextUtils.TruncateAt.END);
            line.addView(title, flexible());
            stars.setPadding(dp(8), dp(2), 0, 0);
            line.addView(stars);
            addView(line);
            meta.setPadding(0, dp(3), 0, 0);
            addView(meta);
            LayoutParams params = new LayoutParams(MATCH_PARENT, WRAP_CONTENT);
            params.topMargin = dp(12);
            addView(bar, params);
        }

        void bind(Board task) {
            title.setText(task.title);
            title.setTooltipText(task.title);
            stars.setText(task.stars);
            meta.setText(task.metadata);
            meta.setVisibility(task.metadata.isEmpty() ? GONE : VISIBLE);
            bar.bind(task);
        }
    }
}
