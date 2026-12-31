//! Every menu command, with its label and shortcut.
use eframe::egui::{Key, KeyboardShortcut, Modifiers};
const C: Modifiers = Modifiers::COMMAND;
const CS: Modifiers = Modifiers { alt: false, ctrl: false, shift: true, mac_cmd: false, command: true };
const CA: Modifiers = Modifiers { alt: true, ctrl: false, shift: false, mac_cmd: false, command: true };
const N: Modifiers = Modifiers::NONE;
const S: Modifiers = Modifiers::SHIFT;
const A: Modifiers = Modifiers::ALT;

macro_rules! cmds { ($($v:ident $l:literal $(($m:expr, $k:ident))?),* $(,)?) => {
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum Cmd { $($v),* }
    impl Cmd {
        pub const ALL: &'static [Cmd] = &[$(Cmd::$v),*];
        pub fn label(self) -> &'static str { match self { $(Cmd::$v => $l),* } }
        pub fn shortcut(self) -> Option<KeyboardShortcut> { match self { $(Cmd::$v => { let _s: Option<KeyboardShortcut> = None; $(let _s = Some(KeyboardShortcut::new($m, Key::$k));)? _s }),* } }
    }
}}
cmds! {
    New "New…" (C, N), Open "Open…" (C, O), Place "Place image as layer…", AddFont "Add font file…", Save "Save" (C, S), SaveAs "Save as…" (CS, S), Export "Export image…" (CA, S), Batch "Change many pictures…", Close "Close" (C, W), Quit "Quit" (C, Q),
    Undo "Undo" (C, Z), Redo "Redo" (CS, Z), Cut "Cut", Copy "Copy", CopyMerged "Copy merged", Paste "Paste", Clear "Clear" (N, Delete),
    FillFg "Fill with foreground" (A, Backspace), FillBg "Fill with background" (C, Backspace), StrokeSel "Stroke selection…", HealSel "Heal selection" (S, Delete), Transform "Free transform" (C, T),
    ImageSize "Image size…" (CA, I), CanvasSize "Canvas size…" (CA, C), CropSel "Crop to selection", Trim "Trim transparent edges",
    RotCw "Rotate 90° clockwise", RotCcw "Rotate 90° counter-clockwise", Rot180 "Rotate 180°", RotAny "Rotate by angle…", FlipH "Flip horizontally", FlipV "Flip vertically", Frame "Frame…", Colors "Colors of the picture to swatches",
    AutoTone "Auto tone" (CS, L), AutoContrast "Auto contrast",
    LayerNew "New layer" (CS, N), LayerDup "Duplicate layer" (C, J), LayerDel "Delete layer", LayerGroup "Group layer" (C, G), LayerUngroup "Ungroup" (CS, G), LayerClip "Clip to layer below" (CA, G),
    LayerRaster "Rasterize layer", LayerMerge "Merge down" (C, E), LayerFlatten "Flatten image" (CS, E), LayerStamp "Stamp visible to new layer", LayerUp "Bring forward" (C, CloseBracket), LayerDown "Send backward" (C, OpenBracket),
    LayerFlipH "Flip layer horizontally", LayerFlipV "Flip layer vertically",
    LayerAllFrames "Show layer in all frames",
    Play "Play or stop" (S, Enter), FrameAdd "Copy frame", FrameDraw "New drawing frame", FrameTween "Fill in between…", FrameDel "Delete frame", FramePrev "Previous frame" (N, Comma), FrameNext "Next frame" (N, Period),
    FrameLeft "Move frame earlier", FrameRight "Move frame later", FrameReverse "Reverse frames", FramesFromLayers "One frame per layer", FrameFlatten "Merge layers in each frame", AnimDel "Remove animation", Timeline "Show timeline", Onion "Show neighboring frames",
    MaskAdd "Add mask", MaskInvert "Invert mask", MaskApply "Apply mask", MaskDel "Delete mask",
    SelAll "Select all" (C, A), SelNone "Deselect" (C, D), SelInv "Invert selection" (CS, I), SelLayer "Select layer content", SelRange "Color range…",
    SelFeather "Feather…" (CS, F), SelGrow "Expand…", SelShrink "Contract…", SelBorder "Border…", SelSmooth "Smooth…", SelMask "Selection to mask",
    ZoomIn "Zoom in" (C, Equals), ZoomOut "Zoom out" (C, Minus), Fit "Fit on screen" (C, Num0), Actual "Actual pixels" (C, Num1), Grid "Show grid" (C, Quote), Rulers "Show rulers" (C, R), GuidesMid "Guide lines through the middle", GuidesDel "Remove guide lines", Snap "Snap to guide lines and edges", Panels "Show panels" (N, Tab), Motion "Interface animations",
    LastFilter "Repeat last filter" (CA, F), SwapColors "Swap colors" (N, X), ResetColors "Default colors" (N, D), Graphics "Graphics…", Help "Shortcuts and help" (N, F1),
}
