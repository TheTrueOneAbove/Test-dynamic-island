package com.dynamicisland.companion

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.KeyEvent
import android.view.WindowManager
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout

/**
 * The question box behind the pull-down gesture. A see-through activity that only holds the
 * keyboard focus: what you type is drawn by the island itself (orb, text, caret), the same way
 * the Windows island does it. Enter sends; tapping outside or Back closes it.
 */
class AskActivity : Activity() {
    companion object {
        var current: AskActivity? = null

        fun open(ctx: Context) {
            ctx.startActivity(Intent(ctx, AskActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION))
        }
    }

    private lateinit var edit: EditText
    private var sent = false

    override fun onCreate(b: Bundle?) {
        super.onCreate(b)
        current = this
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE or WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING)
        window.setBackgroundDrawable(GradientDrawable(GradientDrawable.Orientation.TOP_BOTTOM, intArrayOf(Color.argb(150, 0, 0, 0), Color.argb(60, 0, 0, 0), Color.TRANSPARENT)))
        val root = FrameLayout(this).apply { setOnClickListener { close() } }
        edit = EditText(this).apply {
            alpha = 0.01f // the island draws the text; this only receives it
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
            imeOptions = EditorInfo.IME_ACTION_SEND
            setOnEditorActionListener { _, id, ev ->
                if (id == EditorInfo.IME_ACTION_SEND || id == EditorInfo.IME_ACTION_DONE || ev?.keyCode == KeyEvent.KEYCODE_ENTER) { send(); true } else false
            }
            addTextChangedListener(object : TextWatcher {
                override fun beforeTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun onTextChanged(s: CharSequence?, a: Int, b: Int, c: Int) {}
                override fun afterTextChanged(s: Editable?) { Island.setTyping(s?.toString() ?: "") }
            })
        }
        root.addView(edit, FrameLayout.LayoutParams(FrameLayout.LayoutParams.MATCH_PARENT, dpi(48), Gravity.TOP).apply { topMargin = dpi(40) })
        setContentView(root)
        Island.setTyping("")
        edit.requestFocus()
        edit.post { getSystemService(InputMethodManager::class.java).showSoftInput(edit, InputMethodManager.SHOW_IMPLICIT) }
    }

    private fun send() {
        sent = true
        Island.submit(edit.text.toString())
        finish()
        overridePendingTransition(0, 0)
    }

    private fun close() {
        finish()
        overridePendingTransition(0, 0)
    }

    override fun onDestroy() {
        if (current === this) current = null
        super.onDestroy()
    }

    override fun onPause() {
        super.onPause()
        if (!sent) { Island.endTyping(); if (!isFinishing) finish() }
    }
}
