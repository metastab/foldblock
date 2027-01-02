package org.foldblock.App

import android.Manifest
import android.app.Activity
import android.app.AppOpsManager
import android.app.usage.StorageStatsManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.drawable.Drawable
import android.media.MediaScannerConnection
import android.media.ThumbnailUtils
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.Process
import android.os.StatFs
import android.os.storage.StorageManager
import android.provider.MediaStore
import android.provider.Settings
import android.util.Base64
import android.util.LruCache
import android.util.Size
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
import java.io.ByteArrayOutputStream
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest
import java.util.concurrent.Executors

@InvokeArg
class PathArgs {
    lateinit var path: String
}

@InvokeArg
class ThumbnailArgs {
    lateinit var path: String
    var isVideo: Boolean = false
}

@InvokeArg
class UrlArgs {
    lateinit var url: String
}

@InvokeArg
class ReleaseCheckArgs {
    var currentVersion: String = "0.0.0"
}

@InvokeArg
class PathsArgs {
    var paths: List<String> = emptyList()
}

@InvokeArg
class LimitArgs {
    var limit: Int = 10
}

@InvokeArg
class PackageArgs {
    lateinit var packageName: String
}

@TauriPlugin
class FoldblockBridgePlugin(private val activity: Activity) : Plugin(activity) {
    private var webView: WebView? = null
    private var backCallback: OnBackPressedCallback? = null
    private val ioExecutor = Executors.newFixedThreadPool(4) { runnable ->
        Thread(runnable, "foldblock-bridge-io").apply { isDaemon = true }
    }
    private val iconCache = object : LruCache<String, String>(120) {}
    private val thumbCache = object : LruCache<String, String>(160) {}

    override fun load(webView: WebView) {
        this.webView = webView
        webView.isVerticalScrollBarEnabled = false
        webView.isHorizontalScrollBarEnabled = false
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

    @Command
    fun notifyMediaDeleted(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(PathsArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid arguments: ${ex.message}")
            return
        }
        ioExecutor.execute {
            try {
                val cleanPaths = args.paths
                    .map { it.trim() }
                    .filter { it.startsWith("/storage/") || it.startsWith("/sdcard/") }
                    .distinct()

                if (cleanPaths.isEmpty()) {
                    invoke.resolve(JSObject().apply { put("notified", 0) })
                    return@execute
                }

                val resolver = activity.applicationContext.contentResolver
                val filesUri = MediaStore.Files.getContentUri("external")
                for (path in cleanPaths) {
                    try {
                        resolver.delete(
                            filesUri,
                            "${MediaStore.MediaColumns.DATA} = ?",
                            arrayOf(path)
                        )
                    } catch (_: Exception) {
                        // Best-effort MediaStore row removal; MediaScannerConnection still runs below.
                    }
                }

                MediaScannerConnection.scanFile(
                    activity.applicationContext,
                    cleanPaths.toTypedArray(),
                    null,
                    null
                )

                invoke.resolve(JSObject().apply { put("notified", cleanPaths.size) })
            } catch (ex: Exception) {
                invoke.reject("MediaStore sync failed: ${ex.message}")
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun getPkgVersionCode(info: PackageInfo): Long {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            info.longVersionCode
        } else {
            info.versionCode.toLong()
        }
    }

    @Suppress("DEPRECATION")
    private fun getSigningCertSha256(info: PackageInfo): String? {
        return try {
            val sigBytes = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val si = info.signingInfo ?: return null
                val signers = if (si.hasMultipleSigners()) si.apkContentsSigners else si.signingCertificateHistory
                signers?.firstOrNull()?.toByteArray()
            } else {
                info.signatures?.firstOrNull()?.toByteArray()
            } ?: return null
            val digest = MessageDigest.getInstance("SHA-256").digest(sigBytes)
            digest.joinToString("") { "%02x".format(it) }
        } catch (_: Exception) {
            null
        }
    }

    @Suppress("DEPRECATION")
    private fun getInstalledPkgInfo(pm: PackageManager, packageName: String): PackageInfo? {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                val flags = PackageManager.GET_SIGNING_CERTIFICATES.toLong()
                pm.getPackageInfo(packageName, PackageManager.PackageInfoFlags.of(flags))
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                pm.getPackageInfo(packageName, PackageManager.GET_SIGNING_CERTIFICATES)
            } else {
                pm.getPackageInfo(packageName, PackageManager.GET_SIGNATURES)
            }
        } catch (_: PackageManager.NameNotFoundException) {
            null
        } catch (_: Exception) {
            null
        }
    }

    @Suppress("DEPRECATION")
    private fun getArchivePkgInfo(pm: PackageManager, path: String): PackageInfo? {
        return try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                val flags = PackageManager.GET_SIGNING_CERTIFICATES.toLong()
                pm.getPackageArchiveInfo(path, PackageManager.PackageInfoFlags.of(flags))
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                pm.getPackageArchiveInfo(path, PackageManager.GET_SIGNING_CERTIFICATES)
            } else {
                pm.getPackageArchiveInfo(path, PackageManager.GET_SIGNATURES)
            }
        } catch (_: Exception) {
            null
        }
    }

    @Command
    fun inspectApks(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(PathsArgs::class.java)
        } catch (ex: Exception) {
            invoke.reject("Invalid arguments: ${ex.message}")
            return
        }
        ioExecutor.execute {
            try {
                val pm = activity.packageManager
                val items = JSArray()

                for (rawPath in args.paths) {
                    val file = File(rawPath)
                    if (!file.isFile) continue
                    val archive = getArchivePkgInfo(pm, rawPath) ?: continue
                    val pkgName = archive.packageName ?: continue
                    val apkVer = getPkgVersionCode(archive)
                    val apkCert = getSigningCertSha256(archive)
                    val installed = getInstalledPkgInfo(pm, pkgName)

                    val obj = JSObject().apply {
                        put("path", rawPath)
                        put("packageName", pkgName)
                        put("versionCode", apkVer)
                        put("apkCertSha256", apkCert)
                        if (installed != null) {
                            val instVer = getPkgVersionCode(installed)
                            val instCert = getSigningCertSha256(installed)
                            val signatureMismatch = apkCert != null && instCert != null && apkCert != instCert
                            put("installedVersionCode", instVer)
                            put("installedCertSha256", instCert)
                            put("signatureMismatch", signatureMismatch)
                            if (signatureMismatch) {
                                put("updateHint", "Uninstall once to complete signing migration")
                            }
                            val status = when {
                                apkVer == instVer -> "already_installed"
                                apkVer < instVer -> "older_version"
                                else -> "newer_version"
                            }
                            put("status", status)
                        } else {
                            put("installedVersionCode", null)
                            put("installedCertSha256", null)
                            put("signatureMismatch", false)
                            put("status", "not_installed")
                        }
                    }
                    items.put(obj)
                }

                invoke.resolve(JSObject().apply { put("items", items) })
            } catch (ex: Exception) {
                invoke.reject("APK inspection failed: ${ex.message}")
            }
        }
    }

    private fun checkUsageStatsGranted(): Boolean {
        return try {
            val appOps = activity.getSystemService(Context.APP_OPS_SERVICE) as? AppOpsManager
                ?: return false
            val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                appOps.unsafeCheckOpNoThrow(
                    AppOpsManager.OPSTR_GET_USAGE_STATS,
                    Process.myUid(),
                    activity.packageName
                )
            } else {
                @Suppress("DEPRECATION")
                appOps.checkOpNoThrow(
                    AppOpsManager.OPSTR_GET_USAGE_STATS,
                    Process.myUid(),
                    activity.packageName
                )
            }
            if (mode == AppOpsManager.MODE_DEFAULT) {
                activity.checkCallingOrSelfPermission(Manifest.permission.PACKAGE_USAGE_STATS) ==
                    PackageManager.PERMISSION_GRANTED
            } else {
                mode == AppOpsManager.MODE_ALLOWED
            }
        } catch (_: Exception) {
            false
        }
    }

    @Command
    fun hasUsageStatsAccess(invoke: Invoke) {
        val ret = JSObject()
        ret.put("granted", checkUsageStatsGranted())
        invoke.resolve(ret)
    }

    @Command
    fun requestUsageStatsAccess(invoke: Invoke) {
        try {
            val intent = Intent(
                Settings.ACTION_USAGE_ACCESS_SETTINGS,
                Uri.parse("package:${activity.packageName}")
            ).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (_: Exception) {
            try {
                val fallback = Intent(Settings.ACTION_USAGE_ACCESS_SETTINGS).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                activity.startActivity(fallback)
                invoke.resolve()
            } catch (ex: Exception) {
                invoke.reject("Could not open Usage Access settings: ${ex.message}")
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun queryLaunchableApps(pm: PackageManager): List<Pair<String, String>> {
        val mainIntent = Intent(Intent.ACTION_MAIN, null).apply {
            addCategory(Intent.CATEGORY_LAUNCHER)
        }
        val resolves = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            pm.queryIntentActivities(mainIntent, PackageManager.ResolveInfoFlags.of(0))
        } else {
            pm.queryIntentActivities(mainIntent, 0)
        }
        val seen = linkedMapOf<String, String>()
        for (ri in resolves) {
            val pkg = ri.activityInfo?.packageName ?: continue
            if (pkg.isBlank() || seen.containsKey(pkg)) continue
            val label = try {
                ri.loadLabel(pm).toString().ifBlank { pkg }
            } catch (_: Exception) {
                pkg
            }
            seen[pkg] = label
        }
        return seen.entries.map { it.key to it.value }
    }

    private data class AppCacheEntry(
        val packageName: String,
        val appName: String,
        val cacheBytes: Long,
        val dataBytes: Long,
        val appBytes: Long
    )

    @Command
    fun getTopAppCaches(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(LimitArgs::class.java)
        } catch (_: Exception) {
            LimitArgs()
        }
        val limit = args.limit
        ioExecutor.execute {
            try {
                val pm = activity.packageManager
                val hasUsage = checkUsageStatsGranted()
                val canQueryStats = hasUsage && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                val statsManager = if (canQueryStats) {
                    activity.getSystemService(Context.STORAGE_STATS_SERVICE) as? StorageStatsManager
                } else {
                    null
                }
                val userHandle = Process.myUserHandle()
                val launchables = queryLaunchableApps(pm)

                val entries = mutableListOf<AppCacheEntry>()
                var anyStatSucceeded = false

                for ((pkg, label) in launchables) {
                    var cacheBytes = 0L
                    var dataBytes = 0L
                    var appBytes = 0L
                    if (statsManager != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        try {
                            val appInfo = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                                pm.getApplicationInfo(pkg, PackageManager.ApplicationInfoFlags.of(0))
                            } else {
                                @Suppress("DEPRECATION")
                                pm.getApplicationInfo(pkg, 0)
                            }
                            val stats = statsManager.queryStatsForPackage(
                                appInfo.storageUuid,
                                pkg,
                                userHandle
                            )
                            cacheBytes = stats.cacheBytes.coerceAtLeast(0L)
                            dataBytes = stats.dataBytes.coerceAtLeast(0L)
                            appBytes = stats.appBytes.coerceAtLeast(0L)
                            anyStatSucceeded = true
                        } catch (_: Exception) {
                            // Skip individual OEM-restricted packages without failing the full list.
                        }
                    }
                    entries.add(
                        AppCacheEntry(
                            packageName = pkg,
                            appName = label,
                            cacheBytes = cacheBytes,
                            dataBytes = dataBytes,
                            appBytes = appBytes
                        )
                    )
                }

                val statsSupported = canQueryStats && (anyStatSucceeded || launchables.isEmpty())
                val sorted = if (statsSupported) {
                    entries.sortedWith(
                        compareByDescending<AppCacheEntry> { it.cacheBytes }
                            .thenByDescending { it.dataBytes }
                            .thenBy { it.appName.lowercase() }
                    )
                } else {
                    entries.sortedBy { it.appName.lowercase() }
                }

                val sliced = if (limit > 0) sorted.take(limit) else sorted
                val arr = JSArray()
                for (item in sliced) {
                    arr.put(
                        JSObject().apply {
                            put("packageName", item.packageName)
                            put("appName", item.appName)
                            put("cacheBytes", item.cacheBytes)
                            put("dataBytes", item.dataBytes)
                            put("appBytes", item.appBytes)
                        }
                    )
                }

                invoke.resolve(
                    JSObject().apply {
                        put("apps", arr)
                        put("hasUsageStats", hasUsage)
                        put("statsSupported", statsSupported)
                        put("totalApps", entries.size)
                    }
                )
            } catch (ex: Exception) {
                invoke.reject("Failed to query app caches: ${ex.message}")
            }
        }
    }

    @Command
    fun fetchLatestReleaseJson(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ReleaseCheckArgs::class.java)
        } catch (_: Exception) {
            ReleaseCheckArgs()
        }
        ioExecutor.execute {
            var conn: HttpURLConnection? = null
            try {
                val url = URL("https://api.github.com/repos/metastab/foldblock/releases/latest")
                conn = (url.openConnection() as HttpURLConnection).apply {
                    requestMethod = "GET"
                    connectTimeout = 6000
                    readTimeout = 6000
                    instanceFollowRedirects = true
                    setRequestProperty("Accept", "application/vnd.github+json")
                    setRequestProperty("User-Agent", "foldblock/${args.currentVersion}")
                }
                val code = conn.responseCode
                if (code !in 200..299) {
                    invoke.reject("GitHub API returned HTTP $code")
                    return@execute
                }
                val body = conn.inputStream.bufferedReader().use { it.readText() }
                if (body.isBlank()) {
                    invoke.reject("Empty response from GitHub Releases API")
                    return@execute
                }
                invoke.resolve(JSObject().apply { put("json", body) })
            } catch (ex: Exception) {
                invoke.reject("Offline or network error: ${ex.message ?: ex.javaClass.simpleName}")
            } finally {
                conn?.disconnect()
            }
        }
    }

    @Command
    fun openExternalUrl(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(UrlArgs::class.java)
            val url = args.url.trim()
            if (!url.startsWith("https://github.com/metastab/foldblock/releases/")) {
                invoke.reject("Blocked unexpected release URL.")
                return
            }
            val intent = Intent(Intent.ACTION_VIEW, Uri.parse(url)).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject("Unable to open release page: ${ex.message}")
        }
    }

    @Command
    fun openAppInfo(invoke: Invoke) {
        try {
            val args = invoke.parseArgs(PackageArgs::class.java)
            val pkg = args.packageName.trim()
            if (
                pkg.isEmpty() ||
                pkg.contains('/') ||
                pkg.contains('\\') ||
                pkg.contains("..") ||
                pkg.any { it.isISOControl() }
            ) {
                invoke.reject("Invalid package name.")
                return
            }
            val intent = Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.parse("package:$pkg")
            ).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            activity.startActivity(intent)
            invoke.resolve()
        } catch (ex: Exception) {
            invoke.reject("Unable to open App Info: ${ex.message}")
        }
    }

    @Suppress("DEPRECATION")
    private fun bitmapToWebpDataUri(bitmap: Bitmap, quality: Int = 78): String {
        val out = ByteArrayOutputStream()
        val fmt = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Bitmap.CompressFormat.WEBP_LOSSY
        } else {
            Bitmap.CompressFormat.WEBP
        }
        bitmap.compress(fmt, quality, out)
        val b64 = Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
        return "data:image/webp;base64,$b64"
    }

    private fun drawableToDataUri(drawable: Drawable, sizePx: Int = 96): String {
        val bmp = Bitmap.createBitmap(sizePx, sizePx, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bmp)
        drawable.setBounds(0, 0, sizePx, sizePx)
        drawable.draw(canvas)
        return try {
            bitmapToWebpDataUri(bmp, 82)
        } finally {
            bmp.recycle()
        }
    }

    @Command
    fun getAppIcon(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(PackageArgs::class.java)
        } catch (_: Exception) {
            invoke.resolve(JSObject().apply { put("dataUri", null) })
            return
        }
        val pkg = args.packageName.trim()
        if (pkg.isEmpty() || pkg.contains('/') || pkg.contains('\\')) {
            invoke.resolve(JSObject().apply { put("dataUri", null) })
            return
        }
        val cacheKey = "app:$pkg"
        val cached = synchronized(iconCache) { iconCache.get(cacheKey) }
        if (cached != null) {
            invoke.resolve(JSObject().apply { put("dataUri", cached) })
            return
        }
        ioExecutor.execute {
            try {
                val drawable = activity.packageManager.getApplicationIcon(pkg)
                val uri = drawableToDataUri(drawable, 96)
                synchronized(iconCache) { iconCache.put(cacheKey, uri) }
                invoke.resolve(JSObject().apply { put("dataUri", uri) })
            } catch (_: Exception) {
                invoke.resolve(JSObject().apply { put("dataUri", null) })
            }
        }
    }

    @Command
    fun getApkIcon(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(PathArgs::class.java)
        } catch (_: Exception) {
            invoke.resolve(JSObject().apply { put("dataUri", null) })
            return
        }
        val rawPath = args.path.trim()
        if (!rawPath.lowercase().endsWith(".apk")) {
            invoke.resolve(JSObject().apply { put("dataUri", null) })
            return
        }
        val cacheKey = "apk:$rawPath"
        val cached = synchronized(iconCache) { iconCache.get(cacheKey) }
        if (cached != null) {
            invoke.resolve(JSObject().apply { put("dataUri", cached) })
            return
        }
        ioExecutor.execute {
            try {
                val file = resolveSafePublicFile(rawPath)
                val pm = activity.packageManager
                val pkgInfo = getArchivePkgInfo(pm, file.absolutePath)
                val appInfo = pkgInfo?.applicationInfo
                if (appInfo == null) {
                    invoke.resolve(JSObject().apply { put("dataUri", null) })
                    return@execute
                }
                appInfo.sourceDir = file.absolutePath
                appInfo.publicSourceDir = file.absolutePath
                val drawable = appInfo.loadIcon(pm)
                val uri = drawableToDataUri(drawable, 96)
                synchronized(iconCache) { iconCache.put(cacheKey, uri) }
                invoke.resolve(JSObject().apply { put("dataUri", uri) })
            } catch (_: Exception) {
                invoke.resolve(JSObject().apply { put("dataUri", null) })
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun decodeScaledBitmapFallback(file: File, targetSize: Int): Bitmap? {
        return try {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.absolutePath, bounds)
            val maxDim = maxOf(bounds.outWidth, bounds.outHeight)
            if (maxDim <= 0) return null
            var sample = 1
            while (maxDim / (sample * 2) >= targetSize) {
                sample *= 2
            }
            val opts = BitmapFactory.Options().apply { inSampleSize = sample }
            val full = BitmapFactory.decodeFile(file.absolutePath, opts) ?: return null
            val thumb = ThumbnailUtils.extractThumbnail(full, targetSize, targetSize)
            if (thumb != full) full.recycle()
            thumb
        } catch (_: Exception) {
            null
        }
    }

    @Command
    fun getMediaThumbnail(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(ThumbnailArgs::class.java)
        } catch (_: Exception) {
            invoke.resolve(JSObject().apply { put("dataUri", null) })
            return
        }
        val rawPath = args.path.trim()
        val isVideo = args.isVideo
        val cacheKey = if (isVideo) "vid:$rawPath" else "img:$rawPath"
        val cached = synchronized(thumbCache) { thumbCache.get(cacheKey) }
        if (cached != null) {
            invoke.resolve(JSObject().apply { put("dataUri", cached) })
            return
        }
        ioExecutor.execute {
            var bmp: Bitmap? = null
            try {
                val file = resolveSafePublicFile(rawPath)
                if (!file.isFile) {
                    invoke.resolve(JSObject().apply { put("dataUri", null) })
                    return@execute
                }
                bmp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val sz = Size(128, 128)
                    if (isVideo) {
                        ThumbnailUtils.createVideoThumbnail(file, sz, null)
                    } else {
                        ThumbnailUtils.createImageThumbnail(file, sz, null)
                    }
                } else {
                    if (isVideo) {
                        ThumbnailUtils.createVideoThumbnail(
                            file.absolutePath,
                            MediaStore.Images.Thumbnails.MINI_KIND
                        )
                    } else {
                        decodeScaledBitmapFallback(file, 128)
                    }
                }
                val resultBmp = bmp
                if (resultBmp == null) {
                    invoke.resolve(JSObject().apply { put("dataUri", null) })
                    return@execute
                }
                val uri = bitmapToWebpDataUri(resultBmp, 72)
                synchronized(thumbCache) { thumbCache.put(cacheKey, uri) }
                invoke.resolve(JSObject().apply { put("dataUri", uri) })
            } catch (_: Exception) {
                invoke.resolve(JSObject().apply { put("dataUri", null) })
            } finally {
                bmp?.recycle()
            }
        }
    }

    private data class MediaStoreRecentCandidate(
        val path: String,
        val name: String,
        val parentFolder: String,
        val sizeBytes: Long,
        val modifiedEpochMs: Long,
        val extension: String?
    )

    private fun isMediaStoreNoise(path: String, nameLower: String, sizeBytes: Long): Boolean {
        if (sizeBytes <= 0L || nameLower.isEmpty() || nameLower.startsWith(".")) return true
        val lower = path.lowercase()
        if (
            lower.startsWith("/storage/emulated/0/android/data") ||
            lower.startsWith("/storage/emulated/0/android/obb") ||
            lower.startsWith("/sdcard/android/data") ||
            lower.startsWith("/sdcard/android/obb")
        ) {
            return true
        }
        val rel = when {
            lower.startsWith("/storage/emulated/0/") -> lower.removePrefix("/storage/emulated/0/")
            lower.startsWith("/sdcard/") -> lower.removePrefix("/sdcard/")
            else -> lower
        }
        val segments = rel.split('/')
        for (seg in segments) {
            if (seg.isNotEmpty() && (seg.startsWith(".") || seg == "cache")) {
                return true
            }
        }
        return nameLower == ".nomedia" ||
            nameLower.endsWith(".tmp") ||
            nameLower.endsWith(".temp") ||
            nameLower.endsWith(".log") ||
            nameLower.endsWith(".bak") ||
            nameLower.endsWith(".nomedia")
    }

    private fun parentFolderLabel(fullPath: String): String {
        val lastSlash = fullPath.lastIndexOf('/')
        if (lastSlash <= 0) return "Shared Storage"
        val parent = fullPath.substring(0, lastSlash)
        return when {
            parent == "/storage/emulated/0" || parent == "/sdcard" -> "Shared Storage"
            parent.startsWith("/storage/emulated/0/") -> parent.removePrefix("/storage/emulated/0/")
            parent.startsWith("/sdcard/") -> parent.removePrefix("/sdcard/")
            else -> parent.substringAfterLast('/').ifBlank { "Shared Storage" }
        }
    }

    @Command
    fun getMediaStoreOverview(invoke: Invoke) {
        val args = try {
            invoke.parseArgs(LimitArgs::class.java)
        } catch (_: Exception) {
            LimitArgs().apply { limit = 20 }
        }
        val limit = args.limit.coerceIn(1, 50)
        ioExecutor.execute {
            val imageExts = setOf("jpg", "jpeg", "png", "webp", "gif", "heic", "bmp", "svg")
            val videoExts = setOf("mp4", "mkv", "mov", "avi", "webm", "3gp")
            val audioExts = setOf("mp3", "m4a", "flac", "wav", "ogg", "aac", "opus")
            val docExts = setOf(
                "pdf", "doc", "docx", "ppt", "pptx", "xls", "xlsx",
                "csv", "txt", "md", "rtf", "odt"
            )

            var dlBytes = 0L
            var dlCount = 0L
            var imgBytes = 0L
            var imgCount = 0L
            var vidBytes = 0L
            var vidCount = 0L
            var audBytes = 0L
            var audCount = 0L
            var docBytes = 0L
            var docCount = 0L
            val recent = ArrayList<MediaStoreRecentCandidate>(limit)
            var minRecentMs = Long.MAX_VALUE
            var minRecentIdx = -1

            try {
                val resolver = activity.applicationContext.contentResolver
                val filesUri = MediaStore.Files.getContentUri("external")
                val projection = arrayOf(
                    MediaStore.MediaColumns.DATA,
                    MediaStore.MediaColumns.DISPLAY_NAME,
                    MediaStore.MediaColumns.SIZE,
                    MediaStore.MediaColumns.DATE_MODIFIED
                )
                val sortOrder = "${MediaStore.MediaColumns.DATE_MODIFIED} DESC"

                resolver.query(filesUri, projection, null, null, sortOrder)?.use { cursor ->
                    val dataIdx = cursor.getColumnIndex(MediaStore.MediaColumns.DATA)
                    val nameIdx = cursor.getColumnIndex(MediaStore.MediaColumns.DISPLAY_NAME)
                    val sizeIdx = cursor.getColumnIndex(MediaStore.MediaColumns.SIZE)
                    val modIdx = cursor.getColumnIndex(MediaStore.MediaColumns.DATE_MODIFIED)

                    while (cursor.moveToNext()) {
                        val path = if (dataIdx >= 0) cursor.getString(dataIdx) else null
                        if (path.isNullOrBlank()) continue
                        val sizeBytes = if (sizeIdx >= 0) cursor.getLong(sizeIdx) else 0L
                        if (sizeBytes <= 0L) continue

                        val lowerPath = path.lowercase()
                        if (
                            lowerPath.startsWith("/storage/emulated/0/android/data") ||
                            lowerPath.startsWith("/storage/emulated/0/android/obb") ||
                            lowerPath.startsWith("/sdcard/android/data") ||
                            lowerPath.startsWith("/sdcard/android/obb")
                        ) {
                            continue
                        }

                        val rawName = if (nameIdx >= 0) cursor.getString(nameIdx) else null
                        val name = if (!rawName.isNullOrBlank()) {
                            rawName
                        } else {
                            path.substringAfterLast('/')
                        }
                        if (name.isBlank()) continue
                        val nameLower = name.lowercase()
                        val dotIdx = nameLower.lastIndexOf('.')
                        val ext = if (dotIdx > 0 && dotIdx < nameLower.length - 1) {
                            nameLower.substring(dotIdx + 1)
                        } else {
                            ""
                        }

                        val isDownload = lowerPath.startsWith("/storage/emulated/0/download/") ||
                            lowerPath.startsWith("/sdcard/download/")
                        if (isDownload) {
                            dlBytes += sizeBytes
                            dlCount += 1L
                        }
                        when {
                            ext in imageExts -> {
                                imgBytes += sizeBytes
                                imgCount += 1L
                            }
                            ext in videoExts -> {
                                vidBytes += sizeBytes
                                vidCount += 1L
                            }
                            ext in audioExts -> {
                                audBytes += sizeBytes
                                audCount += 1L
                            }
                            ext in docExts -> {
                                docBytes += sizeBytes
                                docCount += 1L
                            }
                        }

                        val modSec = if (modIdx >= 0) cursor.getLong(modIdx) else 0L
                        val modMs = if (modSec > 0L) modSec * 1000L else 0L
                        if (modMs > 0L && !isMediaStoreNoise(path, nameLower, sizeBytes)) {
                            val shouldConsider = recent.size < limit || modMs > minRecentMs
                            if (shouldConsider && File(path).isFile) {
                                val candidate = MediaStoreRecentCandidate(
                                    path = path,
                                    name = name,
                                    parentFolder = parentFolderLabel(path),
                                    sizeBytes = sizeBytes,
                                    modifiedEpochMs = modMs,
                                    extension = ext.ifEmpty { null }
                                )
                                if (recent.size < limit) {
                                    recent.add(candidate)
                                    if (modMs < minRecentMs) {
                                        minRecentMs = modMs
                                        minRecentIdx = recent.size - 1
                                    }
                                } else if (minRecentIdx >= 0) {
                                    recent[minRecentIdx] = candidate
                                    minRecentMs = Long.MAX_VALUE
                                    minRecentIdx = -1
                                    for (i in recent.indices) {
                                        if (recent[i].modifiedEpochMs < minRecentMs) {
                                            minRecentMs = recent[i].modifiedEpochMs
                                            minRecentIdx = i
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                recent.sortWith(
                    compareByDescending<MediaStoreRecentCandidate> { it.modifiedEpochMs }
                        .thenBy { it.path }
                )

                val recentArr = JSArray()
                for (item in recent) {
                    recentArr.put(
                        JSObject().apply {
                            put("path", item.path)
                            put("name", item.name)
                            put("parentFolder", item.parentFolder)
                            put("sizeBytes", item.sizeBytes)
                            put("modifiedEpochMs", item.modifiedEpochMs)
                            put("extension", item.extension)
                        }
                    )
                }

                val categoriesObj = JSObject().apply {
                    put("downloads", JSObject().apply { put("bytes", dlBytes); put("count", dlCount) })
                    put("images", JSObject().apply { put("bytes", imgBytes); put("count", imgCount) })
                    put("videos", JSObject().apply { put("bytes", vidBytes); put("count", vidCount) })
                    put("audio", JSObject().apply { put("bytes", audBytes); put("count", audCount) })
                    put("documents", JSObject().apply { put("bytes", docBytes); put("count", docCount) })
                }

                invoke.resolve(
                    JSObject().apply {
                        put("recentFiles", recentArr)
                        put("categories", categoriesObj)
                        put("queriedAtMs", System.currentTimeMillis())
                    }
                )
            } catch (ex: Exception) {
                invoke.reject("MediaStore query failed: ${ex.message}")
            }
        }
    }
}
