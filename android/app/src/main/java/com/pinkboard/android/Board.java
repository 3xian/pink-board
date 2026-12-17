package com.pinkboard.android;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;

final class Board {
    final String title, stars, metadata, step;
    final int progress;

    private Board(JSONObject row) throws JSONException {
        title = text(row, "content", 512, true);
        String difficulty = text(row, "difficulty", 6, true);
        stars = switch (difficulty) {
            case "easy" -> "★";
            case "medium" -> "★★";
            case "hard" -> "★★★";
            default -> throw invalid();
        };
        Object value = row.get("progress");
        if (!(value instanceof Integer)) throw invalid();
        progress = (int) value;
        if (progress < 0 || progress > 100 || !Boolean.valueOf(progress == 100).equals(row.get("completed")))
            throw invalid();
        String model = text(row, "model", 64, false);
        String level = text(row, "thinking_level", 24, false);
        metadata = model.isEmpty() ? level : level.isEmpty() ? model : model + "  /  " + level;
        step = text(row, "current_step", 100, false);
    }

    private static JSONException invalid() { return new JSONException("Invalid task snapshot"); }

    private static String text(JSONObject row, String key, int limit, boolean required) throws JSONException {
        if (!required && row.isNull(key)) return "";
        Object value = row.get(key);
        if (!(value instanceof String s) || s.codePointCount(0, s.length()) > limit) throw invalid();
        if (!required && s.codePoints().anyMatch(Character::isISOControl)) throw invalid();
        if (s.trim().isEmpty() && required) throw invalid();
        return s.trim();
    }

    static List<Board> parse(String json) throws JSONException {
        JSONArray rows = new JSONObject(json).getJSONArray("tasks");
        if (rows.length() > 256) throw invalid();
        HashSet<String> ids = new HashSet<>();
        List<Board> tasks = new ArrayList<>(rows.length());
        for (int i = 0; i < rows.length(); i++) {
            JSONObject row = rows.getJSONObject(i);
            String id = text(row, "id", 128, true);
            if (!ids.add(id) || !id.matches("[a-zA-Z0-9._:-]+") || id.equals(".") || id.equals("..")) throw invalid();
            tasks.add(new Board(row));
        }
        return tasks;
    }
}
