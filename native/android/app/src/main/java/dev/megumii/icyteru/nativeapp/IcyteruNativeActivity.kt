package dev.megumii.icyteru.nativeapp

import android.Manifest
import android.app.Activity
import android.app.NativeActivity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.window.OnBackInvokedDispatcher
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import android.webkit.MimeTypeMap
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import java.io.File
import java.io.IOException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Thin NativeActivity wrapper for the Slint/Rust `icyteru_native` library.
 * Handles only Android-OS bridges that pure NativeActivity cannot do alone:
 * ForegroundService lifecycle, notifications, SAF file picker, clipboard, URL intents,
 * and system-bar / IME window insets.
 */
class IcyteruNativeActivity : NativeActivity() {
    companion object {
        const val MESSAGES_CHANNEL_ID = "icyteru-messages"
        const val EXTRA_SESSION = "session"
        const val EXTRA_PROFILE = "profile"
        private const val REQ_POST_NOTIFICATIONS = 1001
        private const val REQ_PICK_FILES = 1002
        private const val REQ_PICK_IMAGE = 1003
        private const val SECRETS_KEY = "icyteru-secrets"
        private const val PURPOSE = "purpose"
        private const val LOG = "IcyteruNative"
        private const val PICTURE_SIDE = 2048

        // NativeActivity opens the library by itself, but only a library loaded
        // here is searched for the `external` functions below.
        init {
            System.loadLibrary("icyteru_native")
        }
    }

    // What the picture being picked is for; the activity may be recreated meanwhile.
    private var picturePurpose = ""

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(PURPOSE, picturePurpose)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // The phone's back button and gesture come through here; Rust closes one
        // layer of the app at a time and finishes it when there is nothing left.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT) { nativeBack() }
        }
        picturePurpose = savedInstanceState?.getString(PURPOSE) ?: ""
        createMessageChannel()
        requestNotificationPermissionIfNeeded()
        window.decorView.post { pushSystemBarInsets() }
        handleOpenIntent(intent)
    }

    @Deprecated("The back button is handled in Rust, layer by layer")
    override fun onBackPressed() {
        nativeBack()
    }

    override fun onNewIntent(intent: Intent?) {
        super.onNewIntent(intent)
        if (intent != null) {
            setIntent(intent)
            handleOpenIntent(intent)
        }
    }

    override fun onResume() {
        super.onResume()
        safeForegroundChanged(true)
        if (!IcyteruConnectionService.isRunning) {
            startConnectionService()
        }
        window.decorView.post { pushSystemBarInsets() }
    }

    override fun onPause() {
        safeForegroundChanged(false)
        super.onPause()
    }

    private fun startConnectionService() {
        val intent = Intent(this, IcyteruConnectionService::class.java)
        try {
            ContextCompat.startForegroundService(this, intent)
        } catch (_: Throwable) {
            // Android 12+ may restrict starting FGS from certain background launches.
        }
    }

    private fun createMessageChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(NotificationManager::class.java) ?: return
        if (manager.getNotificationChannel(MESSAGES_CHANNEL_ID) != null) return
        val channel = NotificationChannel(
            MESSAGES_CHANNEL_ID,
            "Messages",
            NotificationManager.IMPORTANCE_HIGH,
        ).apply {
            description = "Notifications for new Hermes replies"
        }
        manager.createNotificationChannel(channel)
    }

    private fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), REQ_POST_NOTIFICATIONS)
            }
        }
    }

    private fun pushSystemBarInsets() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return
        try {
            val density = resources.displayMetrics.density.coerceAtLeast(1f)
            val insets = windowManager.currentWindowMetrics.windowInsets
            val bars = insets.getInsets(android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout())
            val topDp = bars.top / density
            val bottomDp = bars.bottom / density
            safeInsetsChanged(topDp, bottomDp)
        } catch (_: Throwable) {
        }
    }

    private fun handleOpenIntent(intent: Intent) {
        val session = intent.getStringExtra(EXTRA_SESSION) ?: return
        val profile = intent.getStringExtra(EXTRA_PROFILE) ?: ""
        if (session.isNotEmpty()) {
            safeNotificationOpen(session, profile)
        }
    }

    // ---- Methods invoked from Rust via JNI ----

    fun showNotification(title: String, body: String, session: String, profile: String, tag: String) {
        val manager = getSystemService(NotificationManager::class.java) ?: return
        val open = Intent(this, IcyteruNativeActivity::class.java).apply {
            addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            putExtra(EXTRA_SESSION, session)
            putExtra(EXTRA_PROFILE, profile)
        }
        val pending = PendingIntent.getActivity(
            this,
            tag.hashCode(),
            open,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = NotificationCompat.Builder(this, MESSAGES_CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_icyteru)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setAutoCancel(true)
            .setContentIntent(pending)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        manager.notify(tag, 0, notification)
    }

    fun openUrl(url: String) {
        runOnUiThread {
            try {
                startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
            } catch (_: Throwable) {
            }
        }
    }

    fun copyText(text: String) {
        runOnUiThread {
            val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return@runOnUiThread
            clipboard.setPrimaryClip(ClipData.newPlainText("Icyteru Native", text))
        }
    }

    fun pasteText(): String? {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager ?: return null
        val item = clipboard.primaryClip?.getItemAt(0) ?: return null
        return item.coerceToText(this)?.toString()
    }

    fun pickFiles() {
        runOnUiThread {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true)
            }
            @Suppress("DEPRECATION")
            startActivityForResult(intent, REQ_PICK_FILES)
        }
    }

    fun pickImage(purpose: String) {
        runOnUiThread {
            picturePurpose = purpose
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "image/*"
            }
            @Suppress("DEPRECATION")
            startActivityForResult(intent, REQ_PICK_IMAGE)
        }
    }

    /** Moves a file of the app to the Downloads everyone sees. Returns what went wrong, or nothing. */
    fun publish(path: String, name: String): String {
        val source = File(path)
        return try {
            val extension = name.substringAfterLast('.', "").lowercase()
            val mime = MimeTypeMap.getSingleton().getMimeTypeFromExtension(extension) ?: "application/octet-stream"
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val values = ContentValues().apply {
                    put(MediaStore.Downloads.DISPLAY_NAME, name)
                    put(MediaStore.Downloads.MIME_TYPE, mime)
                    put(MediaStore.Downloads.IS_PENDING, 1)
                }
                val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                    ?: return "Android gave no place for it"
                try {
                    val output = contentResolver.openOutputStream(uri) ?: throw IOException("Android did not open it")
                    output.use { out -> source.inputStream().use { it.copyTo(out) } }
                } catch (error: Throwable) {
                    contentResolver.delete(uri, null, null)
                    throw error
                }
                contentResolver.update(uri, ContentValues().apply { put(MediaStore.Downloads.IS_PENDING, 0) }, null, null)
            } else {
                // Older versions want a permission for the shared folder; this one needs none.
                val folder = getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: return "There is no storage"
                source.copyTo(File(folder, name), overwrite = true)
            }
            source.delete()
            ""
        } catch (error: Throwable) {
            error.message ?: error.javaClass.simpleName
        }
    }

    /** Hands a file of the app's cache to whatever opens its kind. Returns what went wrong, or nothing. */
    fun openFile(path: String, mime: String): String {
        return try {
            val uri = FileProvider.getUriForFile(this, "$packageName.files", File(path))
            startActivity(Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            })
            ""
        } catch (error: Throwable) {
            error.message ?: error.javaClass.simpleName
        }
    }

    fun libraryDir(): String = applicationInfo.nativeLibraryDir

    /** The key stays in the keystore of the phone, so a copy of the app's files is worth nothing. */
    private fun secretsKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(SECRETS_KEY, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val purposes = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
        generator.init(
            KeyGenParameterSpec.Builder(SECRETS_KEY, purposes)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    /** Encrypted, or empty when the keystore would not. */
    fun seal(text: String): String {
        return try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, secretsKey())
            Base64.encodeToString(cipher.iv + cipher.doFinal(text.toByteArray()), Base64.NO_WRAP)
        } catch (_: Throwable) {
            ""
        }
    }

    fun unseal(sealed: String): String {
        return try {
            val raw = Base64.decode(sealed, Base64.NO_WRAP)
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, secretsKey(), GCMParameterSpec(128, raw, 0, 12))
            String(cipher.doFinal(raw, 12, raw.size - 12))
        } catch (_: Throwable) {
            ""
        }
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == REQ_PICK_IMAGE) {
            val uri = data?.data
            if (resultCode != Activity.RESULT_OK || uri == null) return
            val purpose = picturePurpose
            Thread {
                val path = readPicture(uri)
                if (path == null) say("Could not read that picture") else toRust { nativeOnImagePicked(purpose, path) }
            }.start()
            return
        }
        if (requestCode != REQ_PICK_FILES || resultCode != Activity.RESULT_OK || data == null) return
        val uris = mutableListOf<Uri>()
        data.clipData?.let { clip ->
            for (i in 0 until clip.itemCount) {
                uris.add(clip.getItemAt(i).uri)
            }
        } ?: data.data?.let { uris.add(it) }

        if (uris.isEmpty()) return
        val outDir = File(cacheDir, "picked").apply { mkdirs() }
        val paths = uris.mapNotNull { uri -> copyUriToCache(uri, outDir) }.toTypedArray()
        if (paths.size < uris.size) say("Could not read some of those files")
        if (paths.isNotEmpty()) {
            safeFilesPicked(paths)
        }
    }

    /** Any picture Android can read, HEIC too, the right way up and no larger than needed. */
    private fun readPicture(uri: Uri): String? {
        val outDir = File(cacheDir, "picked").apply { mkdirs() }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.P) return copyUriToCache(uri, outDir)
        return try {
            val source = ImageDecoder.createSource(contentResolver, uri)
            val picture = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val side = maxOf(info.size.width, info.size.height)
                if (side > PICTURE_SIDE) {
                    val scale = PICTURE_SIDE.toFloat() / side
                    decoder.setTargetSize(
                        (info.size.width * scale).toInt().coerceAtLeast(1),
                        (info.size.height * scale).toInt().coerceAtLeast(1),
                    )
                }
            }
            val dest = File(outDir, "picture-${System.currentTimeMillis()}")
            val format = if (picture.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
            val written = dest.outputStream().use { picture.compress(format, 92, it) }
            picture.recycle()
            if (written) dest.absolutePath else null
        } catch (error: Throwable) {
            Log.e(LOG, "reading a picture", error)
            null
        }
    }

    private fun say(text: String) {
        runOnUiThread { Toast.makeText(this, text, Toast.LENGTH_LONG).show() }
    }

    private fun copyUriToCache(uri: Uri, outDir: File): String? {
        val name = queryDisplayName(uri) ?: "file-${System.currentTimeMillis()}"
        val safeName = name.replace(Regex("[/\\\\:*?\"<>|]"), "_")
        val dest = File(outDir, safeName)
        return try {
            contentResolver.openInputStream(uri)?.use { input ->
                dest.outputStream().use { output -> input.copyTo(output) }
            }
            dest.absolutePath
        } catch (error: Throwable) {
            Log.e(LOG, "copying a picked file", error)
            null
        }
    }

    private fun queryDisplayName(uri: Uri): String? {
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) return cursor.getString(idx)
            }
        }
        return null
    }

    // ---- Native JNI callbacks into Rust ----

    private external fun nativeOnForegroundChanged(foreground: Boolean)
    private external fun nativeOnInsetsChanged(topDp: Float, bottomDp: Float)
    private external fun nativeOnNotificationOpen(session: String, profile: String)
    private external fun nativeOnFilesPicked(paths: Array<String>)
    private external fun nativeOnImagePicked(purpose: String, path: String)
    private external fun nativeBack()

    /** A missing function must not end the app, but it must not go unnoticed either. */
    private fun toRust(call: () -> Unit) {
        try {
            call()
        } catch (error: UnsatisfiedLinkError) {
            Log.e(LOG, "BRIDGE BROKEN", error)
            say("Icyteru is missing a part of itself: ${error.message}")
        }
    }

    private fun safeForegroundChanged(foreground: Boolean) {
        toRust { nativeOnForegroundChanged(foreground) }
    }

    private fun safeInsetsChanged(topDp: Float, bottomDp: Float) {
        toRust { nativeOnInsetsChanged(topDp, bottomDp) }
    }

    private fun safeNotificationOpen(session: String, profile: String) {
        toRust { nativeOnNotificationOpen(session, profile) }
    }

    private fun safeFilesPicked(paths: Array<String>) {
        toRust { nativeOnFilesPicked(paths) }
    }
}
