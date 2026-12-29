package com.umitaltintas.fisilti

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/** What the app is made of, and under which terms (android/licenses.py). */
class LicensesActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val paragraphs = assets.open("licenses.txt").use { it.readBytes() }.decodeToString()
            .split("\n\n").filter { it.isNotBlank() }
        setContent {
            Theme {
                Surface(color = MaterialTheme.colorScheme.background, modifier = Modifier.fillMaxSize()) {
                    val safe = WindowInsets.safeDrawing.asPaddingValues()
                    val direction = LocalLayoutDirection.current
                    Box(contentAlignment = Alignment.TopCenter) {
                        SelectionContainer {
                            LazyColumn(
                                verticalArrangement = Arrangement.spacedBy(12.dp),
                                contentPadding = PaddingValues(
                                    start = 20.dp + safe.calculateStartPadding(direction),
                                    end = 20.dp + safe.calculateEndPadding(direction),
                                    top = 24.dp,
                                    bottom = 24.dp + safe.calculateBottomPadding(),
                                ),
                                modifier = Modifier.statusBarsPadding().widthIn(max = 640.dp).fillMaxSize(),
                            ) {
                                item {
                                    Text(
                                        stringResource(R.string.licenses),
                                        fontSize = 28.sp,
                                        lineHeight = 34.sp,
                                        fontWeight = FontWeight.Bold,
                                        modifier = Modifier.semantics { heading() },
                                    )
                                }
                                item { Text(stringResource(R.string.thanks), fontSize = 15.sp, lineHeight = 22.sp) }
                                items(paragraphs) { Paragraph(it) }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun Paragraph(text: String) {
    if (text.startsWith("# ")) {
        Text(
            text.drop(2),
            fontSize = 18.sp,
            fontWeight = FontWeight.Bold,
            modifier = Modifier.padding(top = 20.dp).semantics { heading() },
        )
    } else {
        Text(
            text,
            fontSize = 13.sp,
            lineHeight = 19.sp,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}
