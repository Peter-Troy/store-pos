// Store POS on Android: backups into Documents, the file picker and "save as".
// Step 7, ticket T7-11. Called only by the engine (Rust, see ../../../../../src/lib.rs).
//
// Why this exists: Android does not let an app write a normal file into a
// shared folder the way Windows does. It offers two services instead, and
// neither needs a storage permission:
//   * MediaStore: an app may add its own files to Documents/. They stay there
//     after the app is uninstalled or its storage is cleared.
//   * The file picker and the "save as" screen: the person chooses one file,
//     and the app may read (or write) just that one.
//
// File copies run on a background thread so the screen never freezes, and every
// call answers exactly once (resolve or reject), so the engine never waits for ever.

package com.storepos.files

import android.app.Activity
import android.content.ContentValues
import android.content.Intent
import android.content.pm.Signature
import android.content.pm.PackageManager
import android.content.pm.PackageInfo
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import android.provider.MediaStore
import android.provider.OpenableColumns
import androidx.activity.result.ActivityResult
import androidx.core.content.FileProvider
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.security.MessageDigest
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

@InvokeArg
class PublishArgs {
    lateinit var path: String
    lateinit var folder: String
    lateinit var name: String
}

@InvokeArg
class PruneArgs {
    lateinit var folder: String
    lateinit var prefix: String
    var keep: Int = 14
}

@InvokeArg
class PickArgs {
    lateinit var destDir: String
}

@InvokeArg
class InstallArgs {
    lateinit var path: String
    /** SHA-256 (hex) of the file as the engine checked it. */
    lateinit var sha256: String
}

@InvokeArg
class SaveAsArgs {
    lateinit var path: String
    lateinit var name: String
    var mime: String = "application/octet-stream"
}

@TauriPlugin
class FilesPlugin(private val activity: Activity) : Plugin(activity) {

    /** "Documents/StorePOS/" — the form MediaStore stores RELATIVE_PATH in. */
    private fun relativePath(folder: String) = Environment.DIRECTORY_DOCUMENTS + "/" + folder + "/"

    /** A folder name we chose ourselves; refuse anything that could climb out of Documents. */
    private fun safeFolder(folder: String): Boolean =
        folder.isNotEmpty() && folder.all { it.isLetterOrDigit() || it == '-' || it == '_' }

    /** Runs `work` off the screen's thread. `work` answers by calling `done`
     *  (never invoke.resolve directly), so a failure after answering can never
     *  answer twice, and anything thrown, even an out-of-memory error, still answers. */
    private fun background(invoke: Invoke, what: String, work: (done: (JSObject) -> Unit) -> Unit) {
        Thread {
            var answered = false
            try {
                work { res -> answered = true; invoke.resolve(res) }
            } catch (e: Throwable) {
                if (!answered) invoke.reject("$what: ${e.message ?: e.javaClass.simpleName}")
            }
        }.start()
    }

    /** A picked file bigger than this is not a Store POS backup (a busy shop's is a
     *  few tens of MB); refusing it stops a wrong pick from filling the tablet. */
    private val maxPickBytes = 500L * 1024 * 1024

    // ---- Documents/<folder> -------------------------------------------------

    @Command
    fun publish(invoke: Invoke) {
        val args = invoke.parseArgs(PublishArgs::class.java)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) {
            invoke.reject("Saving to Documents needs Android 10 or newer.")
            return
        }
        if (!safeFolder(args.folder) || args.name.contains('/')) {
            invoke.reject("Not a valid backup name.")
            return
        }
        background(invoke, "Could not save the backup to Documents") { done ->
            val resolver = activity.contentResolver
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, args.name)
                put(MediaStore.MediaColumns.MIME_TYPE, "application/octet-stream")
                put(MediaStore.MediaColumns.RELATIVE_PATH, relativePath(args.folder))
                // Hidden from other apps until the copy is complete.
                put(MediaStore.MediaColumns.IS_PENDING, 1)
            }
            val collection = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            val uri = resolver.insert(collection, values)
                ?: throw IllegalStateException("Android did not create the file")
            try {
                val out = resolver.openOutputStream(uri) ?: throw IllegalStateException("no output stream")
                out.use { o -> File(args.path).inputStream().use { it.copyTo(o) } }
                val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                resolver.update(uri, done, null, null)
            } catch (e: Exception) {
                // Never leave a half-written backup behind that looks like a real one.
                try { resolver.delete(uri, null, null) } catch (_: Exception) {}
                throw e
            }
            val res = JSObject()
            res.put("uri", uri.toString())
            done(res)
        }
    }

    @Command
    fun prune(invoke: Invoke) {
        val args = invoke.parseArgs(PruneArgs::class.java)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || !safeFolder(args.folder) || args.keep < 1) {
            val res = JSObject(); res.put("deleted", 0); invoke.resolve(res)
            return
        }
        background(invoke, "Could not tidy old backups in Documents") { done ->
            val resolver = activity.contentResolver
            val collection = MediaStore.Files.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
            // Android only lists files this app itself added, so a file the
            // owner put there by hand, or one left by an earlier install, is
            // never touched. The timestamp in the name sorts oldest first.
            val found = mutableListOf<Pair<String, Uri>>()
            resolver.query(
                collection,
                arrayOf(MediaStore.MediaColumns._ID, MediaStore.MediaColumns.DISPLAY_NAME),
                "${MediaStore.MediaColumns.RELATIVE_PATH} = ? AND ${MediaStore.MediaColumns.DISPLAY_NAME} LIKE ?",
                arrayOf(relativePath(args.folder), args.prefix.replace("%", "") + "%"), // loose on purpose; the exact startsWith check below decides
                null
            )?.use { c ->
                val idCol = c.getColumnIndexOrThrow(MediaStore.MediaColumns._ID)
                val nameCol = c.getColumnIndexOrThrow(MediaStore.MediaColumns.DISPLAY_NAME)
                while (c.moveToNext()) {
                    val name = c.getString(nameCol) ?: continue
                    if (!name.startsWith(args.prefix)) continue // LIKE is loose; check exactly
                    found.add(name to Uri.withAppendedPath(collection, c.getLong(idCol).toString()))
                }
            }
            found.sortBy { it.first }
            var deleted = 0
            for ((_, uri) in found.take(maxOf(0, found.size - args.keep))) {
                try {
                    if (resolver.delete(uri, null, null) > 0) deleted++
                } catch (_: Exception) {
                    // One file that will not go must not stop the rest.
                }
            }
            val res = JSObject()
            res.put("deleted", deleted)
            done(res)
        }
    }

    // ---- The file picker ----------------------------------------------------

    @Command
    fun pick(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            // A .db file has no type Android knows, so every file is offered;
            // the engine checks the file itself before using it.
            type = "*/*"
        }
        startActivityForResult(invoke, intent, "pickResult")
    }

    @ActivityCallback
    private fun pickResult(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) {
            val res = JSObject(); res.put("cancelled", true); invoke.resolve(res)
            return
        }
        val args = invoke.parseArgs(PickArgs::class.java)
        background(invoke, "Could not read the chosen file") { done ->
            val dest = File(args.destDir)
            dest.mkdirs()
            // Our own name for the copy, "store-pos-…", so it shows in the backup list
            // and the normal restore takes it from there. The picker's name is only
            // shown, never used as a path.
            val target = File(dest, "store-pos-picked-${System.currentTimeMillis()}.db")
            try {
                val input = activity.contentResolver.openInputStream(uri) ?: throw IllegalStateException("no input stream")
                input.use { i ->
                    target.outputStream().use { o ->
                        val buf = ByteArray(64 * 1024)
                        var total = 0L
                        while (true) {
                            val n = i.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > maxPickBytes) throw IllegalStateException("that file is far too big to be a Store POS backup")
                            o.write(buf, 0, n)
                        }
                    }
                }
            } catch (e: Throwable) {
                target.delete() // never leave half a copy that looks like a backup
                throw e
            }
            val res = JSObject()
            res.put("path", target.absolutePath)
            res.put("name", displayName(uri) ?: "")
            done(res)
        }
    }

    // ---- "Save as" ------------------------------------------------------------

    @Command
    fun saveAs(invoke: Invoke) {
        val args = invoke.parseArgs(SaveAsArgs::class.java)
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = args.mime
            putExtra(Intent.EXTRA_TITLE, args.name)
        }
        startActivityForResult(invoke, intent, "saveAsResult")
    }

    @ActivityCallback
    private fun saveAsResult(invoke: Invoke, result: ActivityResult) {
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) {
            val res = JSObject(); res.put("saved", false); invoke.resolve(res)
            return
        }
        val args = invoke.parseArgs(SaveAsArgs::class.java)
        background(invoke, "Could not save the file there") { done ->
            try {
                // "wt": write, and cut off anything longer that was there before.
                val out = activity.contentResolver.openOutputStream(uri, "wt") ?: throw IllegalStateException("no output stream")
                out.use { o -> File(args.path).inputStream().use { it.copyTo(o) } }
            } catch (e: Throwable) {
                // Never leave half a file behind (a USB stick pulled, storage full):
                // it would hold figures that the activity log never recorded.
                try { DocumentsContract.deleteDocument(activity.contentResolver, uri) } catch (_: Throwable) {}
                throw e
            }
            val res = JSObject()
            res.put("saved", true)
            done(res)
        }
    }

    // ---- Updates (T7-14) --------------------------------------------------------
    // The engine has already downloaded the update, checked its signature with our
    // update key for exactly that version, and made a backup. This hands the file to
    // Android's own "Update this app?" screen, after checking once more, here, that
    // the file is the one the engine checked and is a newer Store POS signed like
    // this one (T7-14 security review). Android then checks the key again itself.

    /** Before the download: is Store POS allowed to install updates? If not, opens
     *  Android's "Allow from this source" switch (first time only) and answers
     *  whether it was switched on, so nothing is downloaded or backed up for nothing. */
    @Command
    fun prepareInstall(invoke: Invoke) {
        if (mayInstall()) {
            val res = JSObject(); res.put("allowed", true); invoke.resolve(res)
            return
        }
        val intent = Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:" + activity.packageName))
        startActivityForResult(invoke, intent, "unknownSourcesResult")
    }

    @ActivityCallback
    private fun unknownSourcesResult(invoke: Invoke, result: ActivityResult) {
        val res = JSObject(); res.put("allowed", mayInstall()); invoke.resolve(res)
    }

    /** Android 8+ asks per app; older Android has one switch for the whole tablet. */
    private fun mayInstall(): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.O || activity.packageManager.canRequestPackageInstalls()

    /** Leftover copies handed to the installer earlier (cache/updates). */
    @Command
    fun clearUpdateCache(invoke: Invoke) {
        File(activity.cacheDir, "updates").listFiles()?.forEach { it.delete() }
        invoke.resolve(JSObject())
    }

    @Command
    fun installApk(invoke: Invoke) {
        val args = invoke.parseArgs(InstallArgs::class.java)
        if (!mayInstall()) {
            val res = JSObject(); res.put("started", false); res.put("notAllowed", true); invoke.resolve(res)
            return
        }
        background(invoke, "Could not open Android's installer") { done ->
            // Only a file inside this app's own private folder.
            val source = File(args.path).canonicalFile
            val ownData = File(activity.applicationInfo.dataDir).canonicalPath + File.separator
            if (!source.isFile || !source.path.startsWith(ownData)) throw IllegalStateException("the downloaded update is missing")

            // The app's own data folder cannot be shared, so the file goes to
            // cache/updates first: the only folder the update provider shares.
            val dir = File(activity.cacheDir, "updates")
            dir.mkdirs()
            dir.listFiles()?.forEach { it.delete() }
            val target = File(dir, "StorePOS-update.apk")
            source.inputStream().use { i -> target.outputStream().use { i.copyTo(it) } }

            // The copy Android will read must be exactly the file the engine checked...
            if (sha256Hex(target) != args.sha256.lowercase()) {
                target.delete()
                throw IllegalStateException("the update file changed after it was checked")
            }
            // ...and Store POS itself, newer than this one, signed like this one.
            val why = notOurUpdate(target)
            if (why != null) {
                target.delete()
                throw IllegalStateException(why)
            }

            val uri = FileProvider.getUriForFile(activity, activity.packageName + ".storepos.updates", target)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            // Opened on the screen's thread; answer only once it really opened. A
            // refusal (no installer, screen pinning) becomes a message, never a crash.
            val opened = CountDownLatch(1)
            var failure: Throwable? = null
            activity.runOnUiThread {
                try {
                    activity.startActivity(intent)
                } catch (e: Throwable) {
                    failure = e
                } finally {
                    opened.countDown()
                }
            }
            if (!opened.await(10, TimeUnit.SECONDS)) throw IllegalStateException("the installer did not answer")
            failure?.let { throw IllegalStateException("Android refused to open its installer (${it.javaClass.simpleName})") }
            val res = JSObject()
            res.put("started", true)
            done(res)
        }
    }

    private fun sha256Hex(f: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        f.inputStream().use { i ->
            val buf = ByteArray(64 * 1024)
            while (true) {
                val n = i.read(buf)
                if (n < 0) break
                md.update(buf, 0, n)
            }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    /** Null when `apk` is Store POS (this app id), newer than what runs now, and
     *  signed with the same key; otherwise why not. */
    @Suppress("DEPRECATION")
    private fun notOurUpdate(apk: File): String? {
        val pm = activity.packageManager
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES
        val incoming = pm.getPackageArchiveInfo(apk.path, flags) ?: return "the update file is not an app"
        val installed = pm.getPackageInfo(activity.packageName, flags)
        if (incoming.packageName != activity.packageName) return "the update file is a different app"
        val code = { p: PackageInfo -> if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) p.longVersionCode else p.versionCode.toLong() }
        if (code(incoming) <= code(installed)) return "the update file is not newer than this version"
        val mine = signers(installed)
        if (mine.isEmpty() || signers(incoming) != mine) return "the update file is not signed like this app"
        return null
    }

    @Suppress("DEPRECATION")
    private fun signers(p: PackageInfo): Set<String> {
        val sigs: Array<Signature>? = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val si = p.signingInfo ?: return emptySet()
            if (si.hasMultipleSigners()) si.apkContentsSigners else si.signingCertificateHistory
        } else {
            p.signatures
        }
        return sigs?.map { s ->
            MessageDigest.getInstance("SHA-256").digest(s.toByteArray()).joinToString("") { "%02x".format(it) }
        }?.toSet() ?: emptySet()
    }

    private fun displayName(uri: Uri): String? =
        try {
            activity.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        } catch (_: Exception) {
            null
        }
}
