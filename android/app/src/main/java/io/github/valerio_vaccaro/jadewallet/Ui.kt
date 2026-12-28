package io.github.valerio_vaccaro.jadewallet

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.widget.Toast
import androidx.annotation.DrawableRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

// The colours of the desktop app.
val Jade = Color(0xFF00C794)
val JadeDark = Color(0xFF041812)
val Background = Color(0xFF0D1210)
val Panel = Color(0xFF161D1A)
val CardColor = Color(0xFF1C2622)
val Raised = Color(0xFF26322D)
val Muted = Color(0xFF96A59E)
val Amber = Color(0xFFE6AA3C)
val Red = Color(0xFFEB645A)
val White = Color(0xFFEBF2EF)

@Composable
fun JadeTheme(content: @Composable () -> Unit) = MaterialTheme(
    colorScheme = darkColorScheme(
        primary = Jade,
        onPrimary = JadeDark,
        primaryContainer = Color(0xFF008C69),
        onPrimaryContainer = White,
        secondary = Jade,
        onSecondary = JadeDark,
        secondaryContainer = Jade,
        onSecondaryContainer = JadeDark,
        background = Background,
        onBackground = White,
        surface = Background,
        onSurface = White,
        onSurfaceVariant = Muted,
        surfaceVariant = Raised,
        surfaceContainerLowest = Background,
        surfaceContainerLow = Panel,
        surfaceContainer = Panel,
        surfaceContainerHigh = CardColor,
        surfaceContainerHighest = Raised,
        outline = Color(0xFF52615A),
        outlineVariant = Color(0xFF33403A),
        error = Red,
    ),
    content = content,
)

@Composable
fun Section(title: String = "", content: @Composable ColumnScope.() -> Unit) = Card(
    colors = CardDefaults.cardColors(containerColor = CardColor, contentColor = White),
    shape = RoundedCornerShape(14.dp),
    modifier = Modifier.fillMaxWidth(),
) {
    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        if (title.isNotEmpty()) Text(title.uppercase(), color = Muted, fontSize = 12.sp, fontWeight = FontWeight.Bold)
        content()
    }
}

@Composable
fun Note(text: String, color: Color = Muted) = Text(text, color = color, fontSize = 13.sp, lineHeight = 18.sp)

@Composable
fun Mono(text: String, modifier: Modifier = Modifier, color: Color = White) =
    Text(text, modifier, color, style = TextStyle(fontFamily = FontFamily.Monospace, fontSize = 12.5.sp, lineHeight = 18.sp))

@Composable
fun Pill(text: String, color: Color) = Text(
    text,
    color = color,
    fontSize = 12.sp,
    fontWeight = FontWeight.Bold,
    maxLines = 1,
    modifier = Modifier.background(color.copy(alpha = 0.18f), RoundedCornerShape(20.dp)).padding(horizontal = 10.dp, vertical = 4.dp),
)

/** A label and its value. */
@Composable
fun Fact(name: String, value: String, color: Color = White, mono: Boolean = false) = Row(Modifier.fillMaxWidth()) {
    Text(name, Modifier.widthIn(min = 104.dp), Muted, fontSize = 14.sp)
    if (mono) Mono(value, color = color) else Text(value, color = color, fontSize = 14.sp)
}

@Composable
private fun Label(text: String, icon: ImageVector?) {
    if (icon != null) Icon(icon, null, Modifier.padding(end = 8.dp).size(18.dp))
    Text(text)
}

@Composable
fun drawable(@DrawableRes id: Int) = ImageVector.vectorResource(id)

@Composable
fun MainButton(text: String, icon: ImageVector? = null, enabled: Boolean = true, onClick: () -> Unit) =
    Button(onClick, Modifier.fillMaxWidth(), enabled) { Label(text, icon) }

@Composable
fun SideButton(text: String, icon: ImageVector? = null, enabled: Boolean = true, color: Color = White, onClick: () -> Unit) =
    OutlinedButton(onClick, enabled = enabled, colors = ButtonDefaults.outlinedButtonColors(contentColor = color)) { Label(text, icon) }

@Composable
fun SmallButton(text: String, icon: ImageVector? = null, enabled: Boolean = true, color: Color = Jade, onClick: () -> Unit) =
    TextButton(onClick, enabled = enabled, colors = ButtonDefaults.textButtonColors(contentColor = color)) { Label(text, icon) }

/** Buttons side by side, on more lines when the screen is narrow. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Buttons(content: @Composable () -> Unit) =
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), itemVerticalAlignment = Alignment.CenterVertically) { content() }

/** One choice of several, by id and name. */
@Composable
fun Choices(options: List<Pair<String, String>>, selected: String, enabled: Boolean = true, choose: (String) -> Unit) = Buttons {
    for ((id, name) in options) FilterChip(id == selected, { choose(id) }, { Text(name) }, enabled = enabled)
}

@Composable
fun Field(
    value: String,
    change: (String) -> Unit,
    label: String,
    modifier: Modifier = Modifier.fillMaxWidth(),
    hint: String = "",
    problem: String? = null,
    enabled: Boolean = true,
    lines: Int = 1,
    number: Boolean = false,
    trailing: (@Composable () -> Unit)? = null,
) = OutlinedTextField(
    value,
    change,
    modifier,
    enabled,
    label = { Text(label) },
    placeholder = { Text(hint, color = Muted) },
    supportingText = problem?.let { { Text(it) } },
    isError = problem != null,
    singleLine = lines == 1,
    maxLines = if (lines == 1) 1 else lines,
    trailingIcon = trailing,
    // Addresses and URLs: the keyboard must not "correct" or learn them.
    keyboardOptions = KeyboardOptions(
        capitalization = KeyboardCapitalization.None,
        autoCorrectEnabled = false,
        keyboardType = if (number) KeyboardType.Decimal else KeyboardType.Uri,
    ),
)

/** Text behind a line that opens and closes it. */
@Composable
fun Foldable(title: String, content: @Composable ColumnScope.() -> Unit) {
    var open by remember { mutableStateOf(false) }
    Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Text(
            (if (open) "▾  " else "▸  ") + title,
            Modifier.fillMaxWidth().clickable(role = Role.Button) { open = !open }.padding(vertical = 8.dp),
            color = Jade,
            fontWeight = FontWeight.Medium,
        )
        if (open) content()
    }
}

@Composable
fun QrCode(content: String, modifier: Modifier = Modifier) {
    val rows = remember(content) { Native.qr(content)?.lines().orEmpty() }
    if (rows.isEmpty()) return
    Canvas(modifier.background(Color.White, RoundedCornerShape(8.dp)).padding(16.dp).semantics { contentDescription = "QR code of the address" }) {
        // Whole pixels keep the modules sharp and without gaps.
        val module = (size.minDimension / rows.size).toInt().coerceAtLeast(1).toFloat()
        val start = ((size.minDimension - module * rows.size) / 2).toInt().toFloat()
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, bit ->
                if (bit == '1') drawRect(Color.Black, Offset(start + x * module, start + y * module), Size(module, module))
            }
        }
    }
}

@Composable
fun CopyButton(text: String, label: String = "Copy") {
    val context = LocalContext.current
    SmallButton(label, drawable(R.drawable.ic_copy)) { context.copy(text) }
}

@Composable
fun LinkButton(url: String, label: String = "Explorer") {
    val context = LocalContext.current
    SmallButton(label, drawable(R.drawable.ic_open)) { context.browse(url) }
}

fun Context.copy(text: String) {
    val clip = ClipData.newPlainText(getString(R.string.app_name), text)
    (getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)
    // Later versions of Android show this by themselves.
    if (Build.VERSION.SDK_INT < 33) Toast.makeText(this, "Copied", Toast.LENGTH_SHORT).show()
}

fun Context.pasteText(): String {
    val clip = (getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip ?: return ""
    if (clip.itemCount == 0) return ""
    return clip.getItemAt(0).coerceToText(this).toString().trim()
}

fun Context.browse(url: String) {
    try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(this, "No browser found", Toast.LENGTH_SHORT).show()
    }
}

fun short(text: String, head: Int = 10, tail: Int = 8) =
    if (text.length > head + tail + 2) "${text.take(head)}…${text.takeLast(tail)}" else text

fun signedSat(sat: Long) = if (sat >= 0) "+$sat sat" else "$sat sat"
