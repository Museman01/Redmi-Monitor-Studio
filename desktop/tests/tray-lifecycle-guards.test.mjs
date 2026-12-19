import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'

test('desktop_preferences exposes read-only close_to_tray helper', async () => {
  const src = await readFile(new URL('../src-tauri/src/desktop_preferences.rs', import.meta.url), 'utf8')
  assert.match(src, /pub\(crate\) fn close_to_tray\(directory: &Path\) -> bool/)
  assert.match(src, /CloseBehavior::CloseWindow/)
  assert.match(src, /fn close_to_tray_is_false_when_archive_or_directory_is_missing/)
  assert.match(src, /fn close_to_tray_reflects_saved_close_behavior_only/)
})

test('main.rs intercepts CloseRequested with tray-availability fallback, toggles visibility, and runs graceful shutdown', async () => {
  const src = await readFile(new URL('../src-tauri/src/main.rs', import.meta.url), 'utf8')
  assert.match(src, /struct TrayAvailable/)
  assert.match(src, /fn decide_close_action\(close_to_tray_pref: bool, tray_available: bool\) -> CloseAction/)
  assert.match(src, /fn decide_toggle_action\(visible: bool, focused: bool\) -> ToggleAction/)
  assert.match(src, /fn toggle_window\(app: &tauri::AppHandle\)/)
  assert.match(src, /fn shutdown_runtime\(app: &tauri::AppHandle\)/)
  assert.match(src, /tauri::WindowEvent::CloseRequested \{ api, \.\. \}/)
  assert.match(src, /desktop_preferences::close_to_tray\(&dir\)/)
  assert.match(src, /CloseAction::HideToTray => \{/)
  assert.match(src, /api\.prevent_close\(\)/)
  assert.match(src, /shutdown_runtime\(app\);\s*app\.exit\(0\);/)
  assert.match(src, /fn close_action_shuts_down_on_normal_exit_or_unavailable_tray/)
  assert.match(src, /fn toggle_action_covers_hide_restore_and_consecutive_switches/)
})
