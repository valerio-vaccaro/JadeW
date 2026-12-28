package io.github.valerio_vaccaro.jadewallet

import android.content.Intent
import android.graphics.Color as AndroidColor
import android.os.Bundle
import android.os.Process
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.List
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

class MainActivity : ComponentActivity() {
    private val store get() = (application as App).store

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.dark(AndroidColor.TRANSPARENT)
        enableEdgeToEdge(bars, bars)
        setContent {
            JadeTheme {
                KeepScreenOn(store.busy)
                Main(store, ::forceQuit)
            }
        }
    }

    // A Jade was plugged in while the app is open.
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        store.refreshUsb()
    }

    /** The Jade can wait minutes for the PIN or a confirmation. */
    @Composable
    private fun KeepScreenOn(on: Boolean) = LaunchedEffect(on) {
        val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        if (on) window.addFlags(flag) else window.clearFlags(flag)
    }

    private fun forceQuit() {
        finishAndRemoveTask()
        Process.killProcess(Process.myPid())
    }
}

enum class Sheet { Jade, Log }

@Composable
private fun Main(store: Store, forceQuit: () -> Unit) {
    var sheet by rememberSaveable { mutableStateOf<Sheet?>(null) }
    var quitting by remember { mutableStateOf(false) }
    val wallet = store.wallet
    BackHandler(store.adding) { store.cancelNewWallet() }
    BackHandler(wallet != null && store.tab != Tab.Overview) { store.tab = Tab.Overview }
    Scaffold(
        topBar = { TopBar(store, { sheet = it }) { quitting = true } },
        bottomBar = { if (wallet != null) Tabs(store) },
    ) { padding ->
        Column(Modifier.fillMaxSize().padding(padding).consumeWindowInsets(padding).imePadding()) {
            Working(store)
            Message(store.error, Red) { store.error = null }
            Message(store.notice, Jade) { store.notice = null }
            // A new scroll position for each page.
            key(wallet?.descriptor, store.adding, store.tab) {
                Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()), Alignment.TopCenter) {
                    Column(
                        // Lines stay readable on tablets.
                        Modifier.widthIn(max = 640.dp).fillMaxWidth().padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        when {
                            wallet == null && store.adding -> NewWalletScreen(store)
                            wallet == null -> HomeScreen(store)
                            store.tab == Tab.Overview -> OverviewScreen(store, wallet) { sheet = Sheet.Jade }
                            store.tab == Tab.Receive -> ReceiveScreen(store, wallet)
                            store.tab == Tab.Send -> SendScreen(store, wallet) { sheet = Sheet.Jade }
                            store.tab == Tab.Coins -> CoinsScreen(store, wallet)
                            else -> ActivityScreen(store, wallet)
                        }
                    }
                }
            }
        }
    }
    when (sheet) {
        Sheet.Jade -> BottomSheet({ sheet = null }) { JadeSheet(store) { sheet = null } }
        Sheet.Log -> BottomSheet({ sheet = null }) { LogSheet(store) }
        null -> {}
    }
    if (quitting) {
        AlertDialog(
            onDismissRequest = { quitting = false },
            title = { Text("Force quit?") },
            text = { Text("Closes Jade Wallet now, without waiting for the current operation. A running sync is cancelled without saving, and a signed transaction that is not broadcast is lost.") },
            confirmButton = { TextButton(forceQuit) { Text("Force quit", color = Red) } },
            dismissButton = { TextButton({ quitting = false }) { Text("Cancel") } },
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BottomSheet(close: () -> Unit, content: @Composable () -> Unit) = ModalBottomSheet(
    onDismissRequest = close,
    sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
    containerColor = Panel,
) {
    Column(Modifier.padding(horizontal = 16.dp).navigationBarsPadding()) { content() }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TopBar(store: Store, open: (Sheet) -> Unit, quit: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val wallet = store.wallet
    TopAppBar(
        colors = TopAppBarDefaults.topAppBarColors(containerColor = Panel),
        title = {
            Column(Modifier.padding(end = 8.dp)) {
                val name = store.saved.find { it.wallet == wallet }?.name
                Text(
                    if (wallet == null) "Jade Wallet" else name ?: "Wallet not saved",
                    fontSize = 19.sp, fontWeight = FontWeight.Bold, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                Text(
                    listOfNotNull(if (wallet == null) "v${store.version}" else wallet.netName, "DEMO · sample data".takeIf { store.demo }).joinToString(" · "),
                    color = if (store.demo) Amber else Muted, fontSize = 12.sp, maxLines = 1,
                )
            }
        },
        actions = {
            if (wallet != null) {
                Box(Modifier.clickable(role = Role.Button, onClickLabel = "Jade connection") { open(Sheet.Jade) }.padding(vertical = 10.dp)) {
                    if (store.jade != null) Pill("Jade connected", Jade) else Pill("Watch-only", Amber)
                }
            }
            IconButton({ menu = true }) { Icon(Icons.Default.MoreVert, "Menu") }
            DropdownMenu(menu, { menu = false }) {
                DropdownMenuItem({ Text("Log") }, { menu = false; open(Sheet.Log) }, leadingIcon = { Icon(drawable(R.drawable.ic_log), null) })
                if (wallet != null) {
                    DropdownMenuItem(
                        { Text("Close wallet") },
                        { menu = false; store.closeWallet() },
                        leadingIcon = { Icon(Icons.Default.Close, null) },
                        enabled = !store.busy,
                    )
                }
                DropdownMenuItem({ Text("Force quit", color = Red) }, { menu = false; quit() })
            }
        },
    )
}

@Composable
private fun Tabs(store: Store) = NavigationBar(containerColor = Panel) {
    for (tab in Tab.entries) {
        NavigationBarItem(
            selected = store.tab == tab,
            onClick = { store.tab = tab },
            icon = {
                Icon(
                    when (tab) {
                        Tab.Overview -> Icons.Default.Home
                        Tab.Receive -> drawable(R.drawable.ic_receive)
                        Tab.Send -> Icons.AutoMirrored.Filled.Send
                        Tab.Coins -> drawable(R.drawable.ic_coins)
                        Tab.Activity -> Icons.AutoMirrored.Filled.List
                    },
                    null,
                )
            },
            label = { Text(tab.name, fontSize = 11.sp, maxLines = 1) },
            colors = NavigationBarItemDefaults.colors(selectedIconColor = JadeDark, selectedTextColor = Jade, indicatorColor = Jade),
        )
    }
}

/** What the wallet is doing now. The desktop app always shows its log for this. */
@Composable
private fun Working(store: Store) {
    if (!store.busy) return
    Column(Modifier.fillMaxWidth().background(Panel)) {
        LinearProgressIndicator(Modifier.fillMaxWidth(), color = Jade, trackColor = Raised)
        Row(Modifier.padding(start = 16.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                store.log.lastOrNull().orEmpty(),
                Modifier.weight(1f).padding(vertical = 10.dp),
                color = Muted, fontSize = 13.sp, maxLines = 6, overflow = TextOverflow.Ellipsis,
            )
            if (store.syncing) SmallButton("Abort", color = Red) { store.abortSync() }
        }
    }
}

/** Stays until the user closes it: some errors say not to use an address. */
@Composable
private fun Message(text: String?, color: Color, close: () -> Unit) {
    if (text == null) return
    Row(
        Modifier.padding(start = 12.dp, end = 12.dp, top = 8.dp).fillMaxWidth()
            .background(color.copy(alpha = 0.16f), RoundedCornerShape(12.dp))
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        SelectionContainer(Modifier.weight(1f).padding(12.dp)) {
            Text(text, color = color, fontSize = 13.sp, maxLines = 10, overflow = TextOverflow.Ellipsis)
        }
        IconButton(close) { Icon(Icons.Default.Close, "Dismiss", tint = color) }
    }
}

@Composable
private fun LogSheet(store: Store) {
    val list = rememberLazyListState()
    LaunchedEffect(store.log.size) { if (store.log.isNotEmpty()) list.scrollToItem(store.log.lastIndex) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text("Log", Modifier.weight(1f), fontWeight = FontWeight.Bold, fontSize = 18.sp)
        CopyButton(store.log.joinToString("\n"))
        SmallButton("Clear") { store.log.clear() }
    }
    LazyColumn(Modifier.fillMaxWidth(), list, verticalArrangement = Arrangement.spacedBy(4.dp)) {
        items(store.log.toList()) { Mono(it, color = if (it.startsWith("ERROR")) Red else Muted) }
    }
}
