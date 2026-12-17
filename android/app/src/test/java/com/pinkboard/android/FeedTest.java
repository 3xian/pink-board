package com.pinkboard.android;

import org.json.JSONException;
import org.junit.Test;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.StringReader;
import java.util.ArrayList;
import java.util.List;

import static org.junit.Assert.*;

public class FeedTest {
    private static final String ROW = """
            {"id":"dot:42","content":"Test Android","difficulty":"hard","progress":56,"completed":false}
            """.trim();
    private static final String SNAPSHOT = "{\"tasks\":[" + ROW + "]}";

    @Test public void secureOriginOnly() {
        assertEquals("https://example.com:8412", new Feed.Profile("https://example.com:8412/", "safe", false).origin);
        for (String origin : new String[]{"http://127.0.0.1:8787", "http://example.com", "ftp://example.com",
                "https://someone@example.com", "https://example.com/token", "https://example.com?foo",
                "https://example.com#token", "https://example.com:99999"}) {
            assertThrows(IllegalArgumentException.class, () -> new Feed.Profile(origin, "safe", false));
        }
        new Feed.Profile("http://127.0.0.1:8787", "safe", true);
        assertThrows(IllegalArgumentException.class, () -> new Feed.Profile("http://elsewhere", "safe", true));
        assertThrows(IllegalArgumentException.class, () -> new Feed.Profile("https://example.com", "hi\nbad", true));
    }

    @Test public void optionalLabels() throws Exception {
        Board legacy = Board.parse(SNAPSHOT).get(0);
        assertEquals("", legacy.step);
        assertEquals("", legacy.metadata);
        assertEquals(56, legacy.progress);
        assertEquals(3, legacy.stars.length());
        Board modern = Board.parse(SNAPSHOT.replace("\"id\"", """
                "model":"Astra","thinking_level":"High","current_step":"Running tests","id"
                """)).get(0);
        assertEquals("Astra  /  High", modern.metadata);
        assertEquals("Running tests", modern.step);
    }

    @Test public void invalidRowsCannotReplaceBoard() {
        for (String invalid : new String[]{SNAPSHOT.replace("false", "true"), SNAPSHOT.replace("56", "-1"),
                SNAPSHOT.replace("56", "56.5"), SNAPSHOT.replace("hard", "none"), SNAPSHOT.replace(ROW, ROW + "," + ROW)}) {
            assertThrows(JSONException.class, () -> Board.parse(invalid));
        }
    }

    @Test public void onlyPublishCompleteSnapshots() throws Exception {
        List<List<Board>> updates = new ArrayList<>();
        String wire = ": ping\r\n\r\nevent: test\ndata: ignored\n\nevent: snapshot\r\ndata: " + SNAPSHOT +
                "\r\n\r\nevent:snapshot\ndata:{\"tasks\":\ndata:[]}\n\nevent:snapshot\ndata:" + SNAPSHOT + "\n";
        Feed.events(new BufferedReader(new StringReader(wire), 2), updates::add);
        assertEquals(2, updates.size());
        assertEquals("Test Android", updates.get(0).get(0).title);
        assertTrue(updates.get(1).isEmpty());
    }

    @Test public void rejectOversizedFrames() {
        String wire = "event:snapshot\ndata:" + "x".repeat(Feed.MAX + 1) + "\n\n";
        assertThrows(IOException.class, () -> Feed.events(new BufferedReader(new StringReader(wire)), rows -> fail()));
    }
}
