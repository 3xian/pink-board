package com.pinkboard.android;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

final class ProfileStore {
    private static final String ALIAS = "pinkboard.connection";
    private final SharedPreferences prefs;

    ProfileStore(Context context) {
        prefs = context.getSharedPreferences("connection", Context.MODE_PRIVATE);
    }

    private SecretKey key() throws Exception {
        KeyStore store = KeyStore.getInstance("AndroidKeyStore");
        store.load(null);
        if (store.containsAlias(ALIAS)) return (SecretKey) store.getKey(ALIAS, null);
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        generator.init(new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build());
        return generator.generateKey();
    }

    Feed.Profile load() {
        String saved = prefs.getString("profile", null);
        if (saved == null) return null;
        try {
            byte[] bytes = Base64.decode(saved, Base64.NO_WRAP);
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key(), new GCMParameterSpec(128, bytes, 0, 12));
            String[] fields = new String(cipher.doFinal(bytes, 12, bytes.length - 12),
                    StandardCharsets.UTF_8).split("\n", 2);
            return new Feed.Profile(fields[0], fields[1], BuildConfig.DEBUG);
        } catch (Exception unavailable) {
            return null;
        }
    }

    boolean save(Feed.Profile profile) {
        try {
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key());
            byte[] iv = cipher.getIV();
            if (iv.length != 12) return false;
            byte[] data = cipher.doFinal((profile.origin + "\n" + profile.token).getBytes(StandardCharsets.UTF_8));
            byte[] result = Arrays.copyOf(iv, iv.length + data.length);
            System.arraycopy(data, 0, result, iv.length, data.length);
            return prefs.edit().putString("profile", Base64.encodeToString(result, Base64.NO_WRAP)).commit();
        } catch (Exception unavailable) {
            return false;
        }
    }

    void forget() { prefs.edit().clear().apply(); }
}
