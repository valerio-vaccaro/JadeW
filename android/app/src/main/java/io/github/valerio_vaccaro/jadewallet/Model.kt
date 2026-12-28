package io.github.valerio_vaccaro.jadewallet

import org.json.JSONArray
import org.json.JSONObject

/** What the library reports, one class per JSON object of android/rust/src/bridge.rs. */

data class WalletInfo(
    val net: String,
    val netName: String,
    val explorer: String,
    val mempush: String,
    val type: String,
    val slug: String,
    val locked: Boolean,
    val relative: Boolean,
    val timelock: String,
    val receiveNote: String?,
    val fingerprint: String,
    val path: String,
    val xpub: String,
    val descriptor: String,
    val defaultName: String,
) {
    fun txUrl(txid: String) = "$explorer/tx/$txid"
    fun addressUrl(address: String) = "$explorer/address/$address"
    fun mempushUrl(txid: String) = "$mempush/transaction/$txid"
}

data class SavedWallet(val name: String, val wallet: WalletInfo)

data class JadeInfo(
    val state: String,
    val firmware: String?,
    val board: String?,
    val config: String?,
    val bluetooth: Boolean?,
    val battery: Int?,
    val batteryMv: Int?,
    val charging: Boolean,
)

data class DerivedAddress(val index: Int, val address: String, val revealed: Boolean)

data class Coin(
    val outpoint: String,
    val txid: String,
    val vout: Int,
    val address: String,
    val sat: Long,
    val height: Long?,
    val confirmations: Long,
    val status: String,
    val reason: String?,
    val estimate: Long?,
) {
    val spendable get() = status == "spendable"
}

data class Tx(val txid: String, val net: Long, val height: Long?, val fee: Long?, val time: Long?)

data class Snapshot(
    val balance: Long = 0,
    val address: String = "",
    val addressIndex: Int = 0,
    val addresses: List<DerivedAddress> = emptyList(),
    val coins: List<Coin> = emptyList(),
    val txs: List<Tx> = emptyList(),
) {
    val spendable get() = coins.filter { it.spendable }.sumOf { it.sat }
    val locked get() = coins.sumOf { it.sat } - spendable
    val nextRelease get() = coins.mapNotNull { it.estimate }.minOrNull()
}

data class Signed(val txid: String, val hex: String, val details: String, val locked: String?)

fun JSONObject.text(key: String): String? = if (isNull(key)) null else getString(key)
fun JSONObject.long(key: String): Long? = if (isNull(key)) null else getLong(key)
fun <T> JSONArray.map(read: (JSONObject) -> T): List<T> = List(length()) { read(getJSONObject(it)) }

fun readWallet(o: JSONObject) = WalletInfo(
    net = o.getString("net"),
    netName = o.getString("netName"),
    explorer = o.getString("explorer"),
    mempush = o.getString("mempush"),
    type = o.getString("type"),
    slug = o.getString("slug"),
    locked = o.getBoolean("locked"),
    relative = o.getBoolean("relative"),
    timelock = o.getString("timelock"),
    receiveNote = o.text("receiveNote"),
    fingerprint = o.getString("fingerprint"),
    path = o.getString("path"),
    xpub = o.getString("xpub"),
    descriptor = o.getString("descriptor"),
    defaultName = o.getString("defaultName"),
)

fun readJade(o: JSONObject) = JadeInfo(
    state = o.getString("state"),
    firmware = o.text("firmware"),
    board = o.text("board"),
    config = o.text("config"),
    bluetooth = if (o.isNull("bluetooth")) null else o.getBoolean("bluetooth"),
    battery = o.long("battery")?.toInt(),
    batteryMv = o.long("batteryMv")?.toInt(),
    charging = o.optBoolean("charging"),
)

fun readSnapshot(o: JSONObject) = Snapshot(
    balance = o.getLong("balance"),
    address = o.getString("address"),
    addressIndex = o.getInt("addressIndex"),
    addresses = o.getJSONArray("addresses").map {
        DerivedAddress(it.getInt("index"), it.getString("address"), it.getBoolean("revealed"))
    },
    coins = o.getJSONArray("coins").map {
        Coin(
            outpoint = it.getString("outpoint"),
            txid = it.getString("txid"),
            vout = it.getInt("vout"),
            address = it.getString("address"),
            sat = it.getLong("sat"),
            height = it.long("height"),
            confirmations = it.getLong("confirmations"),
            status = it.getString("status"),
            reason = it.text("reason"),
            estimate = it.long("estimate"),
        )
    },
    txs = o.getJSONArray("txs").map {
        Tx(it.getString("txid"), it.getLong("net"), it.long("height"), it.long("fee"), it.long("time"))
    },
)
