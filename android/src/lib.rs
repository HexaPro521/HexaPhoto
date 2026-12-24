//! Android entry point and the callbacks used by `HexaActivity.java`.
#![cfg(target_os = "android")]
use android_activity::AndroidApp;
use eframe::egui::{Event, Key};
use hexaphoto::{platform::{self, Incoming, Pick}, ui};
use jni::{JNIEnv, objects::{JByteArray, JObject, JString}, sys::{jint, jlong}};

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    platform::init(app.vm_as_ptr(), app.activity_as_ptr());
    let dir = app.internal_data_path();
    let plan = ui::graphics::plan(dir.as_deref());
    let mut options = eframe::NativeOptions { android_app: Some(app), ..Default::default() };
    plan.apply(&mut options);
    let _ = eframe::run_native("HexaPhoto", options, Box::new(move |cc| Ok(Box::new(plan.launch(cc, dir, vec![])))));
}
fn text(env: &mut JNIEnv, s: &JString) -> Option<String> { if s.is_null() { None } else { env.get_string(s).ok().map(Into::into) } }

#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onFile(mut env: JNIEnv, _: JObject, kind: jint, name: JString, uri: JString, data: JByteArray) {
    let (Some(name), Ok(bytes)) = (text(&mut env, &name), env.convert_byte_array(&data)) else { return };
    let uri = text(&mut env, &uri).unwrap_or_default();
    platform::deliver(Incoming::File { pick: Pick::from(kind as u32), name, uri, bytes });
}
/// `error` is null on success and empty when the user cancelled.
#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onSaved(mut env: JNIEnv, _: JObject, token: jlong, name: JString, uri: JString, error: JString) {
    let (name, uri, error) = (text(&mut env, &name).unwrap_or_default(), text(&mut env, &uri).unwrap_or_default(), text(&mut env, &error));
    platform::deliver(Incoming::Saved { token: token as u64, name, uri, error });
}
#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onText(mut env: JNIEnv, _: JObject, s: JString) {
    let Some(s) = text(&mut env, &s) else { return };
    for (i, part) in s.split('\n').enumerate() {
        if i > 0 { platform::key(Key::Enter) }
        if !part.is_empty() { platform::event(Event::Text(part.into())) }
    }
}
#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onBackspace(_: JNIEnv, _: JObject, n: jint) { for _ in 0..n.clamp(0, 1000) { platform::key(Key::Backspace) } }
#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onBack(_: JNIEnv, _: JObject) { platform::key(Key::BrowserBack) }
#[unsafe(no_mangle)]
extern "system" fn Java_app_hexaphoto_HexaActivity_onInsets(_: JNIEnv, _: JObject, l: jint, t: jint, r: jint, b: jint) { platform::insets([l as f32, t as f32, r as f32, b as f32]) }
