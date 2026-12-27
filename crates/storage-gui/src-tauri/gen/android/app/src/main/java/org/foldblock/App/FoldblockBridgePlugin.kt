package org.foldblock.App

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.StatFs
import android.os.storage.StorageManager
import android.provider.Settings
import android.webkit.MimeTypeMap
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File

@InvokeArg
class PathArgs {
    lateinit var path: String
}

@TauriPlugin
class FoldblockBridgePlugin(private val activity: Activity) : Plugin(activity) {
    private var webView: WebView? = null
    private var backCallback: OnBackPressedCallback? = null

    override fun load(webView: WebView) {
        this.webView = webView
        val compat = activity as? AppCompatActivity ?: return
        val cb = object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() {
                val wv = this@FoldblockBridgePlugin.webView
                if (wv == null) {
                    isEnabled = false
                    compat.onBackPressedDispatcher.onBackPressed()
                    isEnabled = true
                    return
                }
                wv.evaluateJavascript(
                    "(function(){try{return Boolean(window.__FOLDBLOCK_ON_BACK__ && window.__FOLDBLOCK_ON_BACK__());}catch(_){return false;}})()"
                ) { result ->
                    if (result != "true") {
                        isEnabled = false
                        compat.onBackPressedDispatcher.onBackPressed()
                        isEnabled = true
                    }
                }
            }
        }
        backCallback = cb
        compat.onBackPressedDispatcher.addCallback(compat, cb)
    }

    @Command
    fun hasAllFilesAccess(invoke: Invoke) {
        val granted = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            true
        }
        val ret = JSObject()
        ret.put("granted", granted)
        invoke.resolve(ret)
    }

    @Command
    fun requestAllFilesAccess(invoke: Invoke) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            invoke.resolve()
            return
        }
        try {
            val intent = Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:${activity.packageName}")
            ).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (_: Exception) {
            try {
                val fallback = Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                activity.startActivity(fallback)
                invoke.resolve()
            } catch (ex: Exception) {
                invoke.reject("Could not open All files access settings: ${ex.message}")
            }
        }
    }

    @Command
    fun getStorageSummary(invoke: Invoke) {
        try {
            val primaryDir = File("/storage/emulated/0").let {
                if (it.exists()) it else Environment.getExternalStorageDirectory()
            }
            val stat = StatFs(primaryDir.absolutePath)
            val totalBytes = stat.totalBytes
            val freeBytes = stat.availableBytes
            val usedBytes = (totalBytes - freeBytes).coerceAtLeast(0L)

            val externalVolumes = JSArray()
            val seenNames = mutableSetOf<String>()

            val storageManager = activity.getSystemService(Context.STORAGE_SERVICE) as? StorageManager
            if (storageManager != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                for (vol in storageManager.storageVolumes) {
                    if (vol.isPrimary) continue
                    val state = vol.state
                    if (state != Environment.MEDIA_MOUNTED && state != Environment.MEDIA_MOUNTED_READ_ONLY) {
                        continue
                    }
                    val desc = vol.getDescription(activity)?.takeIf { it.isNotBlank() } ?: "External Volume"
                    val dir = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) vol.directory else null
                    var vTotal: Long? = null
                    var vFree: Long? = null
                    if (dir != null && dir.exists()) {
                        try {
                            val vs = StatFs(dir.absolutePath)
                            vTotal = vs.totalBytes
                            vFree = vs.availableBytes
                        } catch (_: Exception) {
                            // Read-only stub: leave capacity null when StatFs is inaccessible
                        }
                    }
                    val obj = JSObject().apply {
                        put("name", desc)
                        put("path", dir?.absolutePath)
                        if (vTotal != null) put("totalBytes", vTotal) else put("totalBytes", null)
                        if (vFree != null) put("freeBytes", vFree) else put("freeBytes", null)
                        put("isRemovable", vol.isRemovable)
                    }
                    seenNames.add(desc)
                    externalVolumes.put(obj)
                }
            }

            // Secondary check via getExternalFilesDirs in case OEM hides a removable volume above.
            val extDirs = activity.getExternalFilesDirs(null)
            if (extDirs.size > 1) {
                for (i in 1 until extDirs.size) {
                    val d = extDirs[i] ?: continue
                    val rootPath = d.absolutePath.substringBefore("/Android/data").ifBlank { d.absolutePath }
                    val label = File(rootPath).name.ifBlank { "External Storage $i" }
                    if (seenNames.contains(label)) continue
                    var vTotal: Long? = null
                    var vFree: Long? = null
                    try {
                        val vs = StatFs(d.absolutePath)
                        vTotal = vs.totalBytes
                        vFree = vs.availableBytes
                    } catch (_: Exception) {
                    }
                    externalVolumes.put(
                        JSObject().apply {
                            put("name", label)
                            put("path", rootPath)
                            if (vTotal != null) put("totalBytes", vTotal) else put("totalBytes", null)
                            if (vFree != null) put("freeBytes", vFree) else put("freeBytes", null)
                            put("isRemovable", true)
                        }
                    )
                }
            }

            val result = JSObject().apply {
                put("totalBytes", totalBytes)
                put("usedBytes", usedBytes)
                put("freeBytes", freeBytes)
                put("externalVolumes", externalVolumes)
            }
            invoke.resolve(result)
        } catch (ex: Exception) {
            invoke.reject("Failed to query Android storage summary: ${ex.message}")
        }
    }

    private fun resolveSafePublicFile(rawPath: String): File {
        val file = File(rawPath).canonicalFile
        val path = file.absolutePath
        val restricted = listOf(
            "/storage/emulated/0/Android/data",
            "/storage/emulated/0/Android/obb",
            "/data",
            "/proc",
            "/sys",
            "/system",
            "/vendor"
        )
        if (restricted.any { path == it || path.startsWith("$it/") }) {
            throw SecurityException("Restricted Android path requires root.")
        }
        if (!file.exists()) {
            throw IllegalArgumentException("File does not exist.")
        }
        return file
    }

    private fun resolveMimeType(file: File): String {
        val ext = file.extension.lowercase()
        if (ext.isNotEmpty()) {
            MimeTypeMap.getSingleton().getMimeTypeFromExtension(ext)?.let { return it }
        }
        return "*/*"
    }

    @Command
    fun openFile(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PathArgs::class.java)
            val file = resolveSafePublicFile(args.path)
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val mime = resolveMimeType(file)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(Intent.createChooser(intent, "Open with"))
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject("Unable to open file: ${ex.message}")
        }
    }

    @Command
    fun shareFile(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PathArgs::class.java)
            val file = resolveSafePublicFile(args.path)
            val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
            val mime = resolveMimeType(file)
            val intent = Intent(Intent.ACTION_SEND).apply {
                type = mime
                putExtra(Intent.EXTRA_STREAM, uri)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(Intent.createChooser(intent, "Share file"))
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject("Unable to share file: ${ex.message}")
        }
    }
}
