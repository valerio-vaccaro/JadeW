package io.github.valerio_vaccaro.jadewallet

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun SyncButton(store: Store) {
    if (store.syncing) {
        SideButton("Abort sync", color = Red) { store.abortSync() }
    } else {
        SideButton("Sync", Icons.Default.Refresh, !store.busy) { store.sync() }
    }
}

/** Spendable and locked totals, with the next release. */
@Composable
fun Spendable(data: Snapshot) = Column {
    Note("Spendable now: ${data.spendable} sat", Jade)
    if (data.locked > 0) {
        Note("Locked: ${data.locked} sat", Amber)
        data.nextRelease?.let { Note("Next release ${Native.releaseText(it)}") }
    }
}

/** Transactions that wait for a block. The balance includes them. */
@Composable
fun Mempool(data: Snapshot) {
    val waiting = data.txs.filter { it.height == null }
    if (waiting.isNotEmpty()) Note("In mempool: ${waiting.size} unconfirmed, ${signedSat(waiting.sumOf { it.net })} (included in the balance)", Amber)
}

@Composable
fun TxRow(tx: Tx, wallet: WalletInfo) = Column {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(signedSat(tx.net), Modifier.weight(1f), if (tx.net >= 0) Jade else Red, fontWeight = FontWeight.Bold)
        if (tx.height != null) Pill("block ${tx.height}", Jade) else Pill("in mempool", Amber)
    }
    Mono(short(tx.txid), color = Muted)
    val details = listOfNotNull(
        tx.time?.let { (if (tx.height == null) "last seen " else "") + Native.formatTime(it) },
        tx.fee?.let { "fee $it sat" },
    )
    if (details.isNotEmpty()) Note(details.joinToString(" · "))
    Buttons {
        CopyButton(tx.txid, "Copy txid")
        LinkButton(wallet.txUrl(tx.txid))
    }
}

@Composable
fun ActivityScreen(store: Store, wallet: WalletInfo) = Section("Transactions") {
    SyncButton(store)
    Mempool(store.data)
    if (store.data.txs.isEmpty()) Note("No transactions yet.")
    store.data.txs.forEachIndexed { i, tx ->
        if (i > 0) HorizontalDivider()
        TxRow(tx, wallet)
    }
}

@Composable
fun ReceiveScreen(store: Store, wallet: WalletInfo) {
    val data = store.data
    val canVerify = store.jade != null && !store.busy
    Section("Receive address") {
        wallet.receiveNote?.let { Note(it, Amber) }
        if (data.address.isEmpty()) {
            Note("No address yet.")
        } else {
            QrCode(data.address, Modifier.align(Alignment.CenterHorizontally).widthIn(max = 280.dp).fillMaxWidth().aspectRatio(1f))
            SelectionContainer { Mono(data.address) }
            Note("First unused address · ${wallet.path}/0/${data.addressIndex}\n${wallet.type}")
        }
        MainButton("Verify on Jade", Icons.Default.Check, canVerify && data.address.isNotEmpty()) { store.verify(data.addressIndex) }
        Note(
            if (store.jade == null) "Watch-only: connect the Jade to verify this address." else "Always verify on the Jade screen before sharing this address.",
            if (store.jade == null) Amber else Muted,
        )
        Buttons {
            CopyButton(data.address, "Copy address")
            SmallButton("New address", Icons.Default.Add, !store.busy) { store.newAddress() }
            LinkButton(wallet.addressUrl(data.address))
        }
    }
    Section("Derived addresses") {
        Note("${data.addresses.size} external addresses from ${wallet.path} · ${wallet.slug}")
        for (address in data.addresses) {
            HorizontalDivider()
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Mono("${address.index}  ${short(address.address, 14, 8)}", Modifier.weight(1f))
                    if (address.revealed) Pill("revealed", Jade) else Pill("new", Amber)
                }
                Buttons {
                    CopyButton(address.address)
                    SmallButton("Verify", Icons.Default.Check, canVerify) { store.verify(address.index) }
                    LinkButton(wallet.addressUrl(address.address))
                }
            }
        }
        SideButton("Derive 10 more addresses", Icons.Default.Add, !store.busy) { store.moreAddresses() }
    }
}

@Composable
fun CoinsScreen(store: Store, wallet: WalletInfo) = Section("Coins (UTXOs)") {
    val data = store.data
    SyncButton(store)
    if (wallet.locked) Note("Timelock: ${wallet.timelock}", Amber)
    Spendable(data)
    if (data.coins.isEmpty()) {
        Note("No coins. Sync the wallet after you receive some.")
        return@Section
    }
    for (coin in data.coins) {
        HorizontalDivider()
        Column {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("${Native.formatBtc(coin.sat)} BTC", Modifier.weight(1f), fontWeight = FontWeight.Bold)
                when (coin.status) {
                    "spendable" -> Pill("spendable", Jade)
                    "locked" -> Pill("locked", Amber)
                    else -> Pill("lock not started", Amber)
                }
            }
            Mono("${short(coin.txid)}:${coin.vout}", color = Muted)
            Mono(short(coin.address, 16, 10), color = Muted)
            Note(coin.height?.let { "block $it, ${coin.confirmations} confirmations" } ?: "in mempool")
            when (coin.status) {
                "locked" -> Note("Release ${Native.releaseText(coin.estimate ?: 0)} · ${coin.reason}", Amber)
                "awaiting" -> Note("The lock starts when this coin confirms.", Amber)
            }
            Buttons {
                CopyButton(coin.outpoint, "Copy txid:output")
                LinkButton(wallet.txUrl(coin.txid))
            }
        }
    }
    Note("Release times are estimates (10 minutes per block, as of the last sync). Time locks follow the chain's median time, about 1 hour behind the clock.")
}

@Composable
fun SendScreen(store: Store, wallet: WalletInfo, connect: () -> Unit) {
    val amounts = store.outputs.map { Native.parseBtc(it.amount) }
    val total = amounts.filter { it > 0 }.fold(0L) { sum, sat -> if (sum > Long.MAX_VALUE - sat) Long.MAX_VALUE else sum + sat }
    val available = store.usableCoins.sumOf { it.sat }
    val feeOk = Native.feeOk(store.fee)
    val outputsOk = store.outputs.all { it.address.isNotBlank() } && amounts.all { it > 0 } && total in 1..available
    store.signed?.let { Signed(store, wallet, it) }
    Section("Send bitcoin") {
        store.outputs.forEachIndexed { i, output ->
            if (i > 0) HorizontalDivider()
            OutputFields(store, i, output) {
                val others = amounts.filterIndexed { j, sat -> j != i && sat > 0 }.sum()
                // Leaves room for the fee, as on the desktop.
                val sat = Math.floorDiv(Math.multiplyExact((available - others).coerceAtLeast(0), 95L), 100L)
                store.outputs[i] = output.copy(amount = Native.formatBtc(sat))
            }
        }
        SmallButton("Add output", Icons.Default.Add) { store.outputs.add(Output()) }
        HorizontalDivider()
        CoinChoice(store, available)
        HorizontalDivider()
        Field(
            store.fee, { store.fee = it }, "Fee (sat/vB)", number = true,
            problem = "Between 0.1 and 1000 sat/vB".takeIf { !feeOk && store.fee.isNotBlank() },
        )
        Buttons {
            for (fee in listOf("0.1", "1")) SmallButton(fee) { store.fee = fee }
        }
        if (total > 0) Text("Total $total sat, plus the fee", fontWeight = FontWeight.Medium)
        Spendable(store.data)
        if (wallet.relative) Note("Change goes back to this wallet, where its lock starts again.", Amber)
        if (!outputsOk && store.outputs.any { it.address.isNotBlank() || it.amount.isNotBlank() }) {
            Note("Each output needs an address and an amount above 0, and the total must not exceed the coins for this payment.", Red)
        }
        if (store.jade == null) {
            Note("Watch-only: connect the Jade to sign.", Amber)
            SideButton("Connect the Jade", drawable(R.drawable.ic_usb), onClick = connect)
        }
        MainButton("Sign with Jade", enabled = store.jade != null && !store.busy && outputsOk && feeOk && store.signed == null) { store.sign() }
        if (store.signed != null) Note("Broadcast or discard the signed transaction above first.")
        if (store.jade != null && store.busy && !store.syncing) {
            Text("Compare with the Jade screen and confirm there:", color = Amber)
            // The last lines name each output, the fee and the next step.
            Mono(store.log.takeLast(2).joinToString("\n"))
        }
    }
}

@Composable
private fun OutputFields(store: Store, i: Int, output: Output, max: () -> Unit) {
    val context = LocalContext.current
    fun set(new: Output) {
        store.outputs[i] = new
    }
    val number = if (store.outputs.size > 1) " ${i + 1}" else ""
    // Two lines, to compare the whole address.
    Field(output.address, { set(output.copy(address = it)) }, "To address$number", lines = 3)
    Field(output.amount, { set(output.copy(amount = it)) }, "Amount in BTC", number = true)
    Buttons {
        SmallButton("Paste address") {
            // Wallets also share addresses as bitcoin:address?amount=…
            val text = context.pasteText()
            set(output.copy(address = if (text.startsWith("bitcoin:", true)) text.substring(8).substringBefore('?') else text))
        }
        SmallButton("Max (95%)", onClick = max)
        if (store.outputs.size > 1) SmallButton("Remove", color = Red) { store.outputs.removeAt(i) }
    }
}

/** Which coins the payment spends, and whether locked coins count. */
@Composable
private fun CoinChoice(store: Store, available: Long) {
    val editable = !store.busy
    Text("Coins to spend")
    Choices(listOf("auto" to "Automatic", "choose" to "Choose coins"), if (store.chooseCoins) "choose" else "auto", editable) { store.chooseCoins = it == "choose" }
    if (store.includeLocked || store.data.coins.any { !it.spendable }) {
        CheckLine(store.includeLocked, editable, { store.includeLocked = it }) { Text("Also spend coins that are still locked", fontSize = 14.sp) }
        if (store.includeLocked) Note("You can sign now, but the network accepts the transaction only after the locks have passed.", Amber)
    }
    if (store.chooseCoins) {
        if (store.data.coins.isEmpty()) Note("No coins. Sync the wallet after you receive some.")
        for (coin in store.data.coins) {
            val usable = coin.spendable || store.includeLocked
            CheckLine(
                usable && coin.outpoint in store.chosen,
                editable && usable,
                { store.chosen = if (it) store.chosen + coin.outpoint else store.chosen - coin.outpoint },
            ) {
                Column {
                    Text("${Native.formatBtc(coin.sat)} BTC", color = if (usable) White else Muted, fontSize = 14.sp)
                    Note(
                        "${short(coin.txid)}:${coin.vout}\n" + when {
                            coin.status == "locked" -> "locked, release ${Native.releaseText(coin.estimate ?: 0)}"
                            coin.status == "awaiting" -> "lock not started"
                            coin.height == null -> "in mempool"
                            else -> "${coin.confirmations} confirmations"
                        },
                    )
                }
            }
        }
    }
    Note("$available sat for this payment and its fee")
}

@Composable
private fun CheckLine(checked: Boolean, enabled: Boolean, change: (Boolean) -> Unit, content: @Composable () -> Unit) = Row(
    Modifier.fillMaxWidth().toggleable(checked, enabled, Role.Checkbox, onValueChange = change).padding(vertical = 6.dp),
    Arrangement.spacedBy(10.dp),
    Alignment.CenterVertically,
) {
    Checkbox(checked, null, enabled = enabled)
    content()
}

@Composable
private fun Signed(store: Store, wallet: WalletInfo, signed: Signed) = Section("Signed — review before broadcast") {
    SelectionContainer { Mono(signed.details) }
    Note("Txid")
    SelectionContainer { Mono(signed.txid) }
    CopyButton(signed.txid, "Copy txid")
    Foldable("Signed transaction (hex)") {
        SelectionContainer { Mono(signed.hex) }
        CopyButton(signed.hex, "Copy hex")
    }
    signed.locked?.let {
        Note("$it Your server refuses it until then. This app forgets it when it closes: copy the hex, or give it to mempush.com, which keeps trying.", Amber)
    }
    MainButton("Broadcast transaction", enabled = !store.busy) { store.broadcast() }
    SideButton("Broadcast with mempush.com", enabled = !store.busy && !store.mempushAccepted) { store.broadcastMempush() }
    if (store.mempushAccepted) {
        Note("mempush.com has the transaction and will push it to the network. Sync later to see it here. Do not spend the same coins again before that.", Amber)
        LinkButton(wallet.mempushUrl(signed.txid), "Follow it on mempush.com")
        SideButton("Done", Icons.Default.Check, !store.busy, Jade) { store.discardSigned() }
    } else {
        SideButton("Discard", enabled = !store.busy, color = Red) { store.discardSigned() }
    }
}
