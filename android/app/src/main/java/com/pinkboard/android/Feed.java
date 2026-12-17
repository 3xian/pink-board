package com.pinkboard.android;

import org.json.JSONException;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.function.Consumer;

final class Feed implements Runnable {
    static final int MAX = 1024 * 1024;
    static final class Profile {
        final String origin, token;

        Profile(String server, String token, boolean debug) {
            URI uri = URI.create(server.trim());
            if (uri.getHost() == null || uri.getRawUserInfo() != null || uri.getRawQuery() != null ||
                uri.getRawFragment() != null || !("".equals(uri.getRawPath()) || "/".equals(uri.getRawPath())) ||
                uri.getPort() > 65535 || uri.getPort() == 0 ||
                !("https".equalsIgnoreCase(uri.getScheme()) ||
                    debug && "http".equalsIgnoreCase(uri.getScheme()) && "127.0.0.1".equals(uri.getHost())))
                throw new IllegalArgumentException();
            if (!token.matches("[!-~]{1,4096}")) throw new IllegalArgumentException();
            this.origin = uri.getScheme() + "://" + uri.getRawAuthority();
            this.token = token;
        }
    }

    private final Profile profile;
    private final Consumer<List<Board>> update;
    private final Consumer<String> status;
    private final Thread worker = new Thread(this, "PinkBoard feed");
    private volatile HttpURLConnection connection;
    private volatile boolean stopped;
    private int delay = 1;
    private static final class Rejected extends IOException {}

    Feed(Profile profile, Consumer<List<Board>> update, Consumer<String> status) {
        this.profile = profile;
        this.update = update;
        this.status = status;
    }

    void start() { worker.start(); }

    void stop() {
        stopped = true;
        worker.interrupt();
        HttpURLConnection active = connection;
        if (active != null) new Thread(active::disconnect, "PinkBoard close").start();
    }

    public void run() {
        boolean first = true;
        while (!stopped) {
            try {
                if (first) {
                    request(false);
                    first = false;
                }
                request(true);
            } catch (Rejected e) {
                if (!stopped) status.accept("Access denied. Check your token in Settings.");
                return;
            } catch (IOException | JSONException e) {
                // Do not log headers, server responses, or task data.
            }
            if (stopped) return;
            status.accept("Disconnected. Retrying in " + delay + "s…");
            try {
                Thread.sleep(delay * 1000L);
            } catch (InterruptedException end) {
                return;
            }
            delay = Math.min(30, delay * 2);
        }
    }

    private void request(boolean stream) throws IOException, JSONException {
        String accept = stream ? "text/event-stream" : "application/json";
        URL url = new URL(profile.origin + (stream ? "/v1/events" : "/v1/tasks"));
        HttpURLConnection c = (HttpURLConnection) url.openConnection();
        connection = c;
        try {
            if (stopped) return;
            c.setConnectTimeout(12000);
            c.setReadTimeout(stream ? 45000 : 12000);
            c.setInstanceFollowRedirects(false);
            c.setUseCaches(false);
            c.setRequestProperty("Authorization", "Bearer " + profile.token);
            c.setRequestProperty("Accept", accept);
            int code = c.getResponseCode();
            if (code == 401 || code == 403) throw new Rejected();
            String mime = c.getContentType();
            if (code != 200 || mime == null || !mime.split(";", 2)[0].trim().equalsIgnoreCase(accept))
                throw new IOException();
            try (BufferedReader reader = new BufferedReader(new InputStreamReader(
                    c.getInputStream(), StandardCharsets.UTF_8.newDecoder()))) {
                if (stream) {
                    events(reader, this::publish);
                } else {
                    StringBuilder json = new StringBuilder();
                    char[] block = new char[8192];
                    int n;
                    while ((n = reader.read(block)) != -1) {
                        if (json.length() + n > MAX) throw new IOException();
                        json.append(block, 0, n);
                    }
                    publish(Board.parse(json.toString()));
                }
            }
        } finally {
            connection = null;
            c.disconnect();
        }
    }

    private void publish(List<Board> tasks) {
        if (stopped) return;
        delay = 1;
        update.accept(tasks);
    }

    static void events(BufferedReader reader, Consumer<List<Board>> update) throws IOException, JSONException {
        StringBuilder line = new StringBuilder(), data = new StringBuilder();
        String type = "";
        int c;
        while ((c = reader.read()) != -1) {
            if (c != '\n') {
                if (line.length() == MAX + 8) throw new IOException();
                line.append((char) c);
                continue;
            }
            if (line.length() > 0 && line.charAt(line.length() - 1) == '\r') line.setLength(line.length() - 1);
            String s = line.toString();
            line.setLength(0);
            if (s.isEmpty()) {
                if ("snapshot".equals(type) && data.length() > 0) update.accept(Board.parse(data.toString()));
                data.setLength(0);
                type = "";
            } else if (s.startsWith("event:")) {
                type = s.substring(6).trim();
            } else if (s.startsWith("data:")) {
                if (data.length() > 0) data.append('\n');
                data.append(s, s.startsWith("data: ") ? 6 : 5, s.length());
                if (data.length() > MAX) throw new IOException();
            }
        }
    }
}
