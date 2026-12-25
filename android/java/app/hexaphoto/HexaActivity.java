package app.hexaphoto;

import android.app.NativeActivity;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.OpenableColumns;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.window.OnBackInvokedDispatcher;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/** Hosts the Rust app and gives it Android's file pickers and soft keyboard. */
public class HexaActivity extends NativeActivity {
    static { System.loadLibrary("hexaphoto_android"); }
    private static final int SAVE = 100;
    private final ExecutorService io = Executors.newSingleThreadExecutor();
    private TypingView typing;
    private long token;
    private byte[] pending;

    native void onFile(int kind, String name, String uri, byte[] data);
    native void onSaved(long token, String name, String uri, String error);
    native void onText(String text);
    native void onBackspace(int count);
    native void onBack();
    native void onInsets(int left, int top, int right, int bottom);

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        typing = new TypingView(this);
        addContentView(typing, new ViewGroup.LayoutParams(1, 1));
        getWindow().getDecorView().setOnApplyWindowInsetsListener((v, in) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets i = in.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                onInsets(i.left, i.top, i.right, i.bottom);
            }
            return v.onApplyWindowInsets(in);
        });
        // Older versions deliver Back as a key press, which the native side sees by itself.
        if (Build.VERSION.SDK_INT >= 33) getOnBackInvokedDispatcher().registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, this::onBack);
        if (state == null) openFrom(getIntent());
    }
    @Override protected void onNewIntent(Intent i) { super.onNewIntent(i); openFrom(i); }
    @Override protected void onDestroy() {
        // The native event loop can only start once per process.
        if (isFinishing()) android.os.Process.killProcess(android.os.Process.myPid());
        super.onDestroy();
    }
    @SuppressWarnings("deprecation")
    private void openFrom(Intent i) {
        if (i == null) return;
        Uri u = Intent.ACTION_SEND.equals(i.getAction()) ? (Uri) i.getParcelableExtra(Intent.EXTRA_STREAM) : i.getData();
        if (u != null) read(0, u, false);
    }

    /** Called from Rust. Kinds match platform::Pick. */
    void pick(int kind) {
        runOnUiThread(() -> {
            Intent i = new Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, kind == 0);
            try { startActivityForResult(i, kind); } catch (Exception e) { onSaved(0, "", "", "No file picker is available"); }
        });
    }
    /** Called from Rust. Writes to uri when given, otherwise asks where to save. */
    void save(long token, String name, String mime, String uri, byte[] data) {
        runOnUiThread(() -> {
            if (!uri.isEmpty()) { write(token, name, Uri.parse(uri), data, false); return; }
            if (pending != null) { onSaved(token, name, "", "Another save is still open"); return; }
            this.token = token;
            pending = data;
            // A generic type stops the picker from adding a second extension to .hexaphoto and .psd.
            Intent i = new Intent(Intent.ACTION_CREATE_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType(mime).putExtra(Intent.EXTRA_TITLE, name);
            try { startActivityForResult(i, SAVE); } catch (Exception e) { pending = null; onSaved(token, name, "", "No file picker is available"); }
        });
    }
    @Override protected void onActivityResult(int code, int result, Intent d) {
        Uri u = result == RESULT_OK && d != null ? d.getData() : null;
        if (code == SAVE) {
            byte[] b = pending;
            pending = null;
            if (b == null) { if (u != null) onSaved(0, "", "", "Android closed HexaPhoto while the picker was open. Please save again."); return; }
            if (u == null) onSaved(token, "", "", ""); else write(token, nameOf(u), u, b, true);
            return;
        }
        ClipData c = d == null || result != RESULT_OK ? null : d.getClipData();
        if (c != null) for (int i = 0; i < c.getItemCount(); i++) read(code, c.getItemAt(i).getUri(), true);
        else if (u != null) read(code, u, true);
    }
    private String nameOf(Uri u) {
        try (Cursor c = getContentResolver().query(u, new String[] { OpenableColumns.DISPLAY_NAME }, null, null, null)) {
            if (c != null && c.moveToFirst() && c.getString(0) != null) return c.getString(0);
        } catch (Exception e) { /* fall through to the link's own name */ }
        String s = u.getLastPathSegment();
        return s == null ? "Image" : s;
    }
    private void read(int kind, Uri u, boolean picked) {
        io.execute(() -> {
            try (InputStream in = getContentResolver().openInputStream(u)) {
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                byte[] b = new byte[1 << 16];
                for (int n; (n = in.read(b)) > 0; ) out.write(b, 0, n);
                onFile(kind, nameOf(u), picked ? u.toString() : "", out.toByteArray());
            } catch (Exception | OutOfMemoryError e) { onSaved(0, "", "", "Could not read the file: " + e.getMessage()); }
        });
    }
    private void write(long token, String name, Uri u, byte[] data, boolean created) {
        io.execute(() -> {
            try (OutputStream out = getContentResolver().openOutputStream(u, "wt")) {
                out.write(data);
            } catch (Exception e) {
                if (created) try { DocumentsContract.deleteDocument(getContentResolver(), u); } catch (Exception x) { /* leave the empty file */ }
                onSaved(token, name, "", "Could not write the file: " + e.getMessage());
                return;
            }
            onSaved(token, name, u.toString(), null);
        });
    }
    /** Called from Rust when Back has nothing left to close. */
    void background() { runOnUiThread(() -> moveTaskToBack(true)); }
    /** Called from Rust when a text field gains or loses focus. */
    void keyboard(boolean on) {
        runOnUiThread(() -> {
            InputMethodManager m = (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
            if (on) { typing.requestFocus(); m.restartInput(typing); m.showSoftInput(typing, 0); }
            else m.hideSoftInputFromWindow(typing.getWindowToken(), 0);
        });
    }

    /** Invisible view that receives soft keyboard input and forwards it to Rust. */
    private final class TypingView extends View {
        private String composing = "";
        TypingView(Context c) { super(c); setFocusable(true); setFocusableInTouchMode(true); }
        @Override public boolean onCheckIsTextEditor() { return true; }
        private void replace(String s) {
            int same = 0;
            while (same < Math.min(s.length(), composing.length()) && s.charAt(same) == composing.charAt(same)) same++;
            if (same > 0 && Character.isHighSurrogate(s.charAt(same - 1))) same--;
            int gone = composing.codePointCount(same, composing.length());
            if (gone > 0) onBackspace(gone);
            if (same < s.length()) onText(s.substring(same));
            composing = s;
        }
        @Override public InputConnection onCreateInputConnection(EditorInfo e) {
            composing = "";
            e.inputType = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            e.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_FLAG_NO_FULLSCREEN;
            return new BaseInputConnection(this, false) {
                @Override public boolean setComposingText(CharSequence t, int p) { replace(t.toString()); return true; }
                @Override public boolean commitText(CharSequence t, int p) { replace(t.toString()); composing = ""; return true; }
                @Override public boolean finishComposingText() { composing = ""; return true; }
                @Override public boolean deleteSurroundingText(int before, int after) { composing = ""; if (before > 0) onBackspace(before); return true; }
                @Override public boolean performEditorAction(int a) { onText("\n"); return true; }
                @Override public boolean sendKeyEvent(KeyEvent k) {
                    if (k.getAction() != KeyEvent.ACTION_DOWN) return true;
                    if (k.getKeyCode() == KeyEvent.KEYCODE_DEL) { composing = ""; onBackspace(1); }
                    else if (k.getKeyCode() == KeyEvent.KEYCODE_ENTER) onText("\n");
                    else if (k.getUnicodeChar() > 0) onText(new String(Character.toChars(k.getUnicodeChar())));
                    return true;
                }
            };
        }
    }
}
