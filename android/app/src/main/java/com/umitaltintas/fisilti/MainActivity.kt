package com.umitaltintas.fisilti

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.database.ContentObserver
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings as SystemSettings
import android.view.inputmethod.InputMethodManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.ProvideTextStyle
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.scale
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInParent
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.flow.first

/** What is left before the keyboard works. */
data class Setup(
    val microphone: Boolean = false,
    val enabled: Boolean = false,
    val chosen: Boolean = false,
)

/** Sets the keyboard up, lets the user try it and keeps the dictionary. */
class MainActivity : ComponentActivity() {
    private var setup by mutableStateOf(Setup())

    /** Android no longer shows the question; only its settings can help. */
    private var refused by mutableStateOf(false)

    /** Counts up when the keyboard's settings button was pressed. */
    private var settingsAsked by mutableIntStateOf(0)

    /** The keyboard is chosen in a system dialog that does not report back. */
    private val chosen = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean) = check()
    }

    private val askMicrophone =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            refused = !granted && !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)
            check()
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        Updates.check(this)
        setContent {
            Theme {
                Screen(
                    setup = setup,
                    refused = refused,
                    settingsAsked = settingsAsked,
                    onMicrophone = ::allowMicrophone,
                    onEnable = { startActivity(Intent(SystemSettings.ACTION_INPUT_METHOD_SETTINGS)) },
                    onChoose = { getSystemService(InputMethodManager::class.java).showInputMethodPicker() },
                )
            }
        }
        for (name in arrayOf(SystemSettings.Secure.DEFAULT_INPUT_METHOD, SystemSettings.Secure.ENABLED_INPUT_METHODS)) {
            contentResolver.registerContentObserver(SystemSettings.Secure.getUriFor(name), false, chosen)
        }
        if (savedInstanceState == null) follow(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        follow(intent)
    }

    /** The keyboard sends the user here for its settings, or when it may not
     * use the microphone. */
    private fun follow(intent: Intent) {
        if (intent.getBooleanExtra(ASK_MICROPHONE, false)) allowMicrophone()
        if (intent.getBooleanExtra(SHOW_SETTINGS, false)) settingsAsked++
    }

    private fun allowMicrophone() {
        if (refused) {
            startActivity(
                Intent(
                    SystemSettings.ACTION_APPLICATION_DETAILS_SETTINGS,
                    Uri.fromParts("package", packageName, null),
                )
            )
        } else {
            askMicrophone.launch(Manifest.permission.RECORD_AUDIO)
        }
    }

    override fun onDestroy() {
        contentResolver.unregisterContentObserver(chosen)
        super.onDestroy()
    }

    override fun onResume() {
        super.onResume()
        check()
    }

    private fun check() {
        val manager = getSystemService(InputMethodManager::class.java)
        val current = SystemSettings.Secure.getString(contentResolver, SystemSettings.Secure.DEFAULT_INPUT_METHOD)
        val microphone = checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        if (microphone) refused = false
        setup = Setup(
            microphone = microphone,
            enabled = manager.enabledInputMethodList.any { it.packageName == packageName },
            chosen = current?.startsWith("$packageName/") == true,
        )
    }

    companion object {
        const val ASK_MICROPHONE = "ask_microphone"
        const val SHOW_SETTINGS = "show_settings"
    }
}

@Composable
fun Theme(content: @Composable () -> Unit) {
    val base = if (isSystemInDarkTheme()) darkColorScheme() else lightColorScheme()
    MaterialTheme(
        colorScheme = base.copy(
            primary = colorResource(R.color.voice),
            onPrimary = colorResource(R.color.voice_on),
            secondary = colorResource(R.color.accent),
            background = colorResource(R.color.page),
            surface = colorResource(R.color.surface),
            onBackground = colorResource(R.color.ink),
            onSurface = colorResource(R.color.ink),
            onSurfaceVariant = colorResource(R.color.sub),
            outline = colorResource(R.color.line),
            outlineVariant = colorResource(R.color.line),
        ),
    ) {
        // Material's letter spacing is made for small text.
        ProvideTextStyle(LocalTextStyle.current.copy(letterSpacing = 0.sp), content)
    }
}

@Composable
private fun Screen(
    setup: Setup,
    refused: Boolean,
    settingsAsked: Int,
    onMicrophone: () -> Unit,
    onEnable: () -> Unit,
    onChoose: () -> Unit,
) {
    val scroll = rememberScrollState()
    val focus = LocalFocusManager.current
    var settingsTop by remember { mutableIntStateOf(0) }
    LaunchedEffect(settingsAsked) {
        if (settingsAsked == 0) return@LaunchedEffect
        // The field to try things in would bring the keyboard back over them.
        focus.clearFocus()
        val top = snapshotFlow { settingsTop }.first { it > 0 }
        scroll.animateScrollTo(top)
    }
    Surface(color = MaterialTheme.colorScheme.background, modifier = Modifier.fillMaxSize()) {
        Box(contentAlignment = Alignment.TopCenter) {
            Column(
                verticalArrangement = Arrangement.spacedBy(28.dp),
                modifier = Modifier
                    .statusBarsPadding()
                    .imePadding()
                    .verticalScroll(scroll)
                    .safeDrawingPadding()
                    .widthIn(max = 560.dp)
                    .padding(horizontal = 20.dp, vertical = 24.dp),
            ) {
                Header()
                UpdateCard()
                val ready = setup.microphone && setup.enabled && setup.chosen
                if (!ready) {
                    Steps(setup, refused, onMicrophone, onEnable, onChoose)
                }
                // Also before the keyboard is chosen: tapping the field is one
                // way to get to the switcher.
                if (setup.enabled) TryIt()
                Column(
                    verticalArrangement = Arrangement.spacedBy(28.dp),
                    modifier = Modifier.onGloballyPositioned { settingsTop = it.positionInParent().y.toInt() },
                ) {
                    KeyboardSettings()
                    ModelChoice()
                }
                Dictionary()
                About()
            }
        }
    }
}

@Composable
private fun Header() {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(44.dp).clip(RoundedCornerShape(12.dp)).background(colorResource(R.color.voice))) {
                // Launchers show the middle two thirds of an icon.
                Image(painterResource(R.drawable.ic_launcher_foreground), null, Modifier.fillMaxSize().scale(1.6f))
            }
            Text(
                stringResource(R.string.app_name),
                fontSize = 30.sp,
                fontWeight = FontWeight.Bold,
                letterSpacing = (-0.5).sp,
                modifier = Modifier.padding(start = 12.dp),
            )
        }
        Text(
            stringResource(R.string.intro),
            fontSize = 16.sp,
            lineHeight = 23.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun UpdateCard() {
    val context = LocalContext.current
    val update = remember(Updates.changes) { Updates.available(context) } ?: return
    val browser = LocalUriHandler.current
    Card {
        Step(
            title = stringResource(R.string.update_title, update.version),
            text = stringResource(R.string.update_text),
            action = stringResource(R.string.update_get),
            done = false,
            next = true,
            onClick = {
                try {
                    browser.openUri(update.url)
                } catch (_: IllegalArgumentException) {
                    // No browser on this phone.
                }
            },
        )
    }
}

@Composable
private fun About() {
    val context = LocalContext.current
    val settings = remember { Settings(context) }
    var updates by remember { mutableStateOf(settings.updates) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Title(stringResource(R.string.about))
        Card {
            Switched(R.string.updates, R.string.updates_text, updates) {
                updates = it
                settings.updates = it
                Updates.changed(context)
            }
            HorizontalDivider(Modifier.padding(start = 16.dp))
            Text(
                stringResource(R.string.licenses),
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(role = Role.Button) {
                        context.startActivity(Intent(context, LicensesActivity::class.java))
                    }
                    .padding(horizontal = 16.dp, vertical = 16.dp),
            )
        }
        Small(stringResource(R.string.version, BuildConfig.VERSION_NAME))
    }
}

@Composable
private fun Card(content: @Composable () -> Unit) {
    Surface(shape = RoundedCornerShape(16.dp), modifier = Modifier.fillMaxWidth()) {
        Column { content() }
    }
}

@Composable
private fun Steps(
    setup: Setup,
    refused: Boolean,
    onMicrophone: () -> Unit,
    onEnable: () -> Unit,
    onChoose: () -> Unit,
) = Card {
    Step(
        title = stringResource(R.string.step_microphone),
        text = stringResource(R.string.step_microphone_text),
        action = stringResource(if (refused) R.string.open_settings else R.string.allow),
        done = setup.microphone,
        next = !setup.microphone,
        onClick = onMicrophone,
    )
    HorizontalDivider(Modifier.padding(start = 16.dp))
    Step(
        title = stringResource(R.string.step_enable),
        text = stringResource(R.string.step_enable_text),
        action = stringResource(R.string.turn_on),
        done = setup.enabled,
        next = setup.microphone && !setup.enabled,
        onClick = onEnable,
    )
    HorizontalDivider(Modifier.padding(start = 16.dp))
    Step(
        title = stringResource(R.string.step_choose),
        text = stringResource(R.string.step_choose_text),
        action = stringResource(R.string.choose),
        done = setup.chosen,
        next = setup.microphone && setup.enabled && !setup.chosen,
        onClick = onChoose,
    )
}

/** One thing to do. Only the next one has its button. */
@Composable
private fun Step(
    title: String,
    text: String,
    action: String,
    done: Boolean,
    next: Boolean,
    onClick: () -> Unit,
) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier.padding(16.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(title, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Small(text)
        }
        when {
            done -> Icon(
                painterResource(R.drawable.ic_check),
                stringResource(R.string.done),
                tint = MaterialTheme.colorScheme.secondary,
                modifier = Modifier
                    .size(32.dp)
                    .clip(CircleShape)
                    .background(colorResource(R.color.soft))
                    .padding(7.dp),
            )

            next -> Button(onClick = onClick) { Text(action) }
        }
    }
}

@Composable
private fun TryIt() {
    var text by rememberSaveable { mutableStateOf("") }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Title(stringResource(R.string.try_title))
        Field(text, { text = it }, stringResource(R.string.try_hint), Modifier.fillMaxWidth(), minLines = 3)
    }
}

@Composable
private fun Title(text: String) = Text(text, fontSize = 20.sp, fontWeight = FontWeight.Bold)

@Composable
private fun Field(
    value: String,
    onChange: (String) -> Unit,
    hint: String,
    modifier: Modifier = Modifier,
    minLines: Int = 1,
    onSubmit: (() -> Unit)? = null,
    secret: Boolean = false,
) = OutlinedTextField(
    value = value,
    onValueChange = onChange,
    placeholder = { Text(hint, color = MaterialTheme.colorScheme.onSurfaceVariant) },
    singleLine = onSubmit != null,
    minLines = minLines,
    shape = RoundedCornerShape(12.dp),
    visualTransformation = if (secret) PasswordVisualTransformation() else VisualTransformation.None,
    keyboardOptions = when {
        secret -> KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done)
        onSubmit != null -> KeyboardOptions(imeAction = ImeAction.Done)
        else -> KeyboardOptions(capitalization = KeyboardCapitalization.Sentences)
    },
    keyboardActions = KeyboardActions(onDone = { onSubmit?.invoke() }),
    colors = OutlinedTextFieldDefaults.colors(
        unfocusedContainerColor = MaterialTheme.colorScheme.surface,
        focusedContainerColor = MaterialTheme.colorScheme.surface,
        focusedBorderColor = MaterialTheme.colorScheme.secondary,
        cursorColor = MaterialTheme.colorScheme.secondary,
    ),
    modifier = modifier,
)

@Composable
private fun ModelChoice() {
    val context = LocalContext.current
    val models = remember { Models(context) }
    var chosen by remember(Downloads.changes) { mutableStateOf(models.chosen) }
    val key = remember { CloudKey(context) }
    var hasKey by remember { mutableStateOf(key.exists) }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Title(stringResource(R.string.model))
        Card {
            SpeechModel.entries.forEachIndexed { i, model ->
                if (i > 0) HorizontalDivider(Modifier.padding(start = 16.dp))
                val here = remember(Downloads.changes, chosen) { models.isHere(model) }
                ModelRow(
                    model, here,
                    chosen = chosen == model,
                    onChoose = {
                        models.chosen = model
                        chosen = model
                    },
                    onDownload = { models.download(model) },
                    onDelete = {
                        models.delete(model)
                        chosen = models.chosen
                        Downloads.changes++
                    },
                )
                if (model.cloud != null && chosen == model) {
                    KeyField(hasKey) {
                        key.write(it)
                        hasKey = key.exists
                    }
                }
            }
        }
        Small(stringResource(R.string.model_text))
    }
}

@Composable
private fun ModelRow(
    model: SpeechModel,
    here: Boolean,
    chosen: Boolean,
    onChoose: () -> Unit,
    onDownload: () -> Unit,
    onDelete: () -> Unit,
) {
    val progress = Downloads.running[model]
    val row = if (here) Modifier.selectable(chosen, role = Role.RadioButton, onClick = onChoose) else Modifier
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = row.padding(start = 16.dp, end = 12.dp, top = 12.dp, bottom = 12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(model.title, fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            Small(stringResource(model.about))
            if (progress != null) {
                LinearProgressIndicator(
                    progress = { progress },
                    color = MaterialTheme.colorScheme.primary,
                    trackColor = MaterialTheme.colorScheme.outline,
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                )
            }
            if (Downloads.failed == model) Small(stringResource(R.string.download_failed))
        }
        when {
            here && model.files != null && !chosen -> TextButton(onClick = onDelete) {
                Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.secondary)
            }

            !here && progress == null -> TextButton(onClick = onDownload) {
                val megabytes = (model.files!!.size / 1_000_000).toInt()
                Text(stringResource(R.string.download, megabytes), color = MaterialTheme.colorScheme.secondary)
            }
        }
        if (here) RadioButton(selected = chosen, onClick = null)
    }
}

@Composable
private fun KeyField(saved: Boolean, onSave: (String) -> Unit) {
    var key by remember { mutableStateOf("") }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        modifier = Modifier.padding(start = 16.dp, end = 12.dp, bottom = 16.dp),
    ) {
        if (saved) {
            Text(stringResource(R.string.key_saved), fontSize = 15.sp, modifier = Modifier.weight(1f))
            TextButton(onClick = { onSave("") }) {
                Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.secondary)
            }
        } else {
            Field(
                key, { key = it }, stringResource(R.string.key_field), Modifier.weight(1f),
                onSubmit = { onSave(key) }, secret = true,
            )
            Button(onClick = { onSave(key) }, enabled = key.isNotBlank()) { Text(stringResource(R.string.save)) }
        }
    }
}

@Composable
private fun KeyboardSettings() {
    val context = LocalContext.current
    val settings = remember { Settings(context) }
    var turkishKeys by remember { mutableStateOf(settings.turkishKeys) }
    var correct by remember { mutableStateOf(settings.correct) }
    var vibrate by remember { mutableStateOf(settings.vibrate) }
    var asks by remember { mutableStateOf(false) }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Title(stringResource(R.string.keyboard))
        Card {
            Switched(R.string.turkish_keys, R.string.turkish_keys_text, turkishKeys) {
                turkishKeys = it
                settings.turkishKeys = it
            }
            HorizontalDivider(Modifier.padding(start = 16.dp))
            Switched(R.string.correct, R.string.correct_text, correct) {
                correct = it
                settings.correct = it
            }
            HorizontalDivider(Modifier.padding(start = 16.dp))
            Switched(R.string.vibrate, null, vibrate) {
                vibrate = it
                settings.vibrate = it
            }
        }
        TextButton(onClick = { asks = true }) {
            Text(stringResource(R.string.forget), color = MaterialTheme.colorScheme.secondary)
        }
    }
    if (asks) {
        AlertDialog(
            onDismissRequest = { asks = false },
            title = { Text(stringResource(R.string.forget_title)) },
            text = { Text(stringResource(R.string.forget_text)) },
            confirmButton = {
                TextButton(onClick = {
                    Typing.forgetAll(context)
                    asks = false
                }) { Text(stringResource(R.string.delete), color = MaterialTheme.colorScheme.secondary) }
            },
            dismissButton = {
                TextButton(onClick = { asks = false }) {
                    Text(stringResource(R.string.cancel), color = MaterialTheme.colorScheme.secondary)
                }
            },
            containerColor = MaterialTheme.colorScheme.surface,
        )
    }
}

@Composable
private fun Switched(title: Int, text: Int?, on: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        modifier = Modifier
            .toggleable(on, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 16.dp, vertical = 12.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Text(stringResource(title), fontSize = 16.sp, fontWeight = FontWeight.SemiBold)
            if (text != null) Small(stringResource(text))
        }
        Switch(
            on,
            onCheckedChange = null,
            colors = SwitchDefaults.colors(
                uncheckedThumbColor = MaterialTheme.colorScheme.onSurfaceVariant,
                uncheckedTrackColor = MaterialTheme.colorScheme.background,
                uncheckedBorderColor = MaterialTheme.colorScheme.onSurfaceVariant,
            ),
        )
    }
}

@Composable
private fun Small(text: String) = Text(
    text,
    fontSize = 14.sp,
    lineHeight = 20.sp,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Dictionary() {
    val context = LocalContext.current
    val store = remember { Terms(context) }
    var terms by remember { mutableStateOf(store.all) }
    var missing by remember { mutableStateOf(store.missingDeveloperTerms()) }
    var term by rememberSaveable { mutableStateOf("") }

    fun change(act: () -> Unit) {
        act()
        terms = store.all
        missing = store.missingDeveloperTerms()
    }

    fun submit() {
        if (term.isBlank()) return
        change { store.add(listOf(term)) }
        term = ""
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Title(stringResource(R.string.dictionary))
        Small(stringResource(R.string.dictionary_text))
        Row(
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Field(
                term,
                { term = it.take(Terms.MAX_LENGTH) },
                stringResource(R.string.dictionary_field),
                Modifier.weight(1f),
                onSubmit = ::submit,
            )
            Button(onClick = ::submit, enabled = term.isNotBlank()) { Text(stringResource(R.string.add)) }
        }
        if (missing.isNotEmpty()) {
            TextButton(onClick = { change { store.add(missing) } }) {
                Text(
                    pluralStringResource(R.plurals.add_developer, missing.size, missing.size),
                    color = MaterialTheme.colorScheme.secondary,
                )
            }
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            for (word in terms) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .clip(RoundedCornerShape(10.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .padding(start = 12.dp),
                ) {
                    Text(word, fontSize = 15.sp, modifier = Modifier.weight(1f, fill = false))
                    IconButton(onClick = { change { store.remove(word) } }, modifier = Modifier.size(40.dp)) {
                        Icon(
                            painterResource(R.drawable.ic_close),
                            stringResource(R.string.remove, word),
                            tint = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }
            }
        }
    }
}
