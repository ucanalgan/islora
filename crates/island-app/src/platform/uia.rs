#![allow(non_upper_case_globals)]

//! Native Windows UI Automation (UIA) server-side providers for custom-drawn
//! windows (Settings window and Quick Controls / Island) plus screen-reader
//! live announcements via `UiaRaiseNotificationEvent`.

use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{
    E_INVALIDARG, E_NOTIMPL, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::{
    IInvokeProvider, IInvokeProvider_Impl, IRangeValueProvider, IRangeValueProvider_Impl,
    IRawElementProviderFragment, IRawElementProviderFragment_Impl, IRawElementProviderFragmentRoot,
    IRawElementProviderFragmentRoot_Impl, IRawElementProviderSimple,
    IRawElementProviderSimple_Impl, IToggleProvider, IToggleProvider_Impl, NavigateDirection,
    NavigateDirection_FirstChild, NavigateDirection_LastChild, NavigateDirection_NextSibling,
    NavigateDirection_Parent, NavigateDirection_PreviousSibling, NotificationKind_ActionCompleted,
    NotificationKind_Other, NotificationProcessing_ImportantMostRecent,
    NotificationProcessing_MostRecent, ProviderOptions, ProviderOptions_ServerSideProvider,
    ProviderOptions_UseComThreading, ToggleState, ToggleState_Off, ToggleState_On,
    UIA_AutomationFocusChangedEventId, UIA_AutomationIdPropertyId, UIA_ButtonControlTypeId,
    UIA_CheckBoxControlTypeId, UIA_ControlTypePropertyId, UIA_E_ELEMENTNOTAVAILABLE,
    UIA_E_ELEMENTNOTENABLED, UIA_HasKeyboardFocusPropertyId, UIA_InvokePatternId,
    UIA_IsContentElementPropertyId, UIA_IsControlElementPropertyId, UIA_IsEnabledPropertyId,
    UIA_IsKeyboardFocusablePropertyId, UIA_IsOffscreenPropertyId, UIA_LiveSettingPropertyId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_RangeValuePatternId, UIA_SliderControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TogglePatternId,
    UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId, UIA_WindowControlTypeId,
    UiaAppendRuntimeId, UiaClientsAreListening, UiaHostProviderFromHwnd, UiaRaiseAutomationEvent,
    UiaRaiseNotificationEvent, UiaRect, UiaReturnRawElementProvider, UiaRootObjectId,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, PostMessageW, WM_APP};
use windows::core::{BOOL, BSTR, HRESULT, IUnknown, IUnknownImpl, Interface, Result, implement};

/// Posted to the owning window when an assistive technology invokes or toggles
/// a custom-drawn child node. `wParam` carries the node's `runtime_id`.
pub const MSG_UIA_INVOKE: u32 = WM_APP + 24;

/// Posts a slider's runtime ID in wParam and its whole percentage in lParam.
pub const MSG_UIA_SET_VALUE: u32 = WM_APP + 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum A11yRole {
    Button,
    Switch,
    TabItem,
    Slider,
    Text,
}

impl A11yRole {
    fn control_type_id(self) -> i32 {
        match self {
            Self::Button => UIA_ButtonControlTypeId.0,
            Self::Switch => UIA_CheckBoxControlTypeId.0,
            Self::TabItem => UIA_TabItemControlTypeId.0,
            Self::Slider => UIA_SliderControlTypeId.0,
            Self::Text => UIA_TextControlTypeId.0,
        }
    }
}

/// Snapshot of one custom-drawn accessible control in screen pixel coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct A11yNode {
    pub runtime_id: i32,
    pub automation_id: String,
    pub name: String,
    pub role: A11yRole,
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub enabled: bool,
    /// Scrolled out of sight. It still works, but nothing is there to point at.
    pub offscreen: bool,
    pub focused: bool,
    pub toggled: Option<bool>,
    pub value_text: Option<String>,
}

impl A11yNode {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        !self.offscreen
            && x >= self.left
            && x < self.left + self.width
            && y >= self.top
            && y < self.top + self.height
    }

    fn uia_rect(&self) -> UiaRect {
        UiaRect {
            left: self.left,
            top: self.top,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Clone)]
pub struct A11yNodeSnapshot {
    pub node: A11yNode,
    pub range_value: Option<A11yRangeValue>,
}

#[derive(Clone, Copy)]
pub struct A11yRangeValue {
    minimum: f64,
    maximum: f64,
    value: f64,
    small_change: f64,
    large_change: f64,
}

impl A11yRangeValue {
    const MIN_PERCENT: f64 = 0.0;
    const MAX_PERCENT: f64 = 100.0;

    pub fn percent(value: u8) -> Self {
        Self {
            minimum: Self::MIN_PERCENT,
            maximum: Self::MAX_PERCENT,
            value: f64::from(value),
            small_change: 1.0,
            large_change: 10.0,
        }
    }
}

fn validate_range_value(value: f64) -> Result<u8> {
    if !(A11yRangeValue::MIN_PERCENT..=A11yRangeValue::MAX_PERCENT).contains(&value) {
        return Err(E_INVALIDARG.into());
    }
    Ok(value.round() as u8)
}

/// Returns `true` if any UI Automation client (screen reader, narrator, etc.) is active.
pub fn clients_listening() -> bool {
    // SAFETY: `UiaClientsAreListening` is a lock-free Win32 status query.
    unsafe { UiaClientsAreListening().as_bool() }
}

/// Annotates a native child Win32 control (such as an `EDIT` field) with an
/// accessible UIA/MSAA name so screen readers never announce an unnamed pane.
pub fn set_hwnd_accessible_name(hwnd: HWND, name: &str) {
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    use windows::Win32::UI::Accessibility::{
        CLSID_AccPropServices, IAccPropServices, PROPID_ACC_NAME,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, OBJID_CLIENT, OBJID_WINDOW};
    use windows::core::HSTRING;

    // SAFETY: COM is initialized on the UI thread; `SetHwndPropStr` is a
    // standard UIA/MSAA annotation API that tolerates failure harmlessly.
    unsafe {
        if let Ok(svc) = CoCreateInstance::<_, IAccPropServices>(
            &CLSID_AccPropServices,
            None,
            CLSCTX_INPROC_SERVER,
        ) {
            let wide = HSTRING::from(name);
            for obj_id in [OBJID_CLIENT.0 as u32, OBJID_WINDOW.0 as u32] {
                let _ = svc.SetHwndPropStr(hwnd, obj_id, CHILDID_SELF, PROPID_ACC_NAME, &wide);
            }
        }
    }
}

/// Converts a client-area DIP rectangle to screen pixel coordinates for UIA.
pub fn dip_rect_to_screen(
    hwnd: HWND,
    scale: f32,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> (f64, f64, f64, f64) {
    let mut pt = POINT {
        x: (x * scale).round() as i32,
        y: (y * scale).round() as i32,
    };
    // SAFETY: `pt` is a valid out-pointer; `ClientToScreen` handles invalid HWNDs gracefully.
    let _ = unsafe { ClientToScreen(hwnd, &mut pt) };
    (
        f64::from(pt.x),
        f64::from(pt.y),
        f64::from((width * scale).max(1.0)),
        f64::from((height * scale).max(1.0)),
    )
}

/// Per-window UI Automation provider host owned by `SettingsWindow` or `App`.
pub struct UiaHost {
    hwnd: HWND,
    name: Arc<Mutex<String>>,
    nodes: Arc<Mutex<Vec<A11yNodeSnapshot>>>,
    provider: IRawElementProviderSimple,
}

impl UiaHost {
    pub fn new(hwnd: HWND, name: &str, automation_id: &str) -> Self {
        let nodes = Arc::new(Mutex::new(Vec::new()));
        let name = Arc::new(Mutex::new(name.to_owned()));
        let root = WindowRootProvider {
            hwnd,
            name: name.clone(),
            automation_id: automation_id.to_owned(),
            nodes: nodes.clone(),
        };
        let provider: IRawElementProviderSimple = root.into();
        Self {
            hwnd,
            name,
            nodes,
            provider,
        }
    }

    pub fn set_name(&self, name: &str) {
        let mut guard = self.name.lock().unwrap_or_else(|e| e.into_inner());
        name.clone_into(&mut guard);
    }

    pub fn update_nodes(&self, next: Vec<A11yNode>) {
        self.update_node_snapshots(
            next.into_iter()
                .map(|node| A11yNodeSnapshot {
                    node,
                    range_value: None,
                })
                .collect(),
        );
    }

    pub fn update_node_snapshots(&self, next: Vec<A11yNodeSnapshot>) {
        let mut guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        *guard = next;
    }

    /// Handles `WM_GETOBJECT` for the owning window.
    pub fn on_get_object(&self, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        if lparam.0 as i32 != UiaRootObjectId {
            return None;
        }
        // SAFETY: `self.hwnd` is the active window and `self.provider` is a valid COM UIA root.
        let result =
            unsafe { UiaReturnRawElementProvider(self.hwnd, wparam, lparam, &self.provider) };
        Some(result)
    }

    /// Announces a live message to active screen readers (no-op when none are listening).
    pub fn announce(&self, activity_id: &str, message: &str, assertive: bool) {
        if message.is_empty() {
            return;
        }
        // SAFETY: `UiaClientsAreListening` is a lock-free Win32 status query.
        if !unsafe { UiaClientsAreListening().as_bool() } {
            return;
        }
        let kind = if assertive {
            NotificationKind_Other
        } else {
            NotificationKind_ActionCompleted
        };
        let processing = if assertive {
            NotificationProcessing_ImportantMostRecent
        } else {
            NotificationProcessing_MostRecent
        };
        // SAFETY: `self.provider` is a valid `IRawElementProviderSimple` and BSTRs are owned.
        let _ = unsafe {
            UiaRaiseNotificationEvent(
                &self.provider,
                kind,
                processing,
                &BSTR::from(message),
                &BSTR::from(activity_id),
            )
        };
    }

    /// Notifies assistive technologies that keyboard focus moved to the currently
    /// focused child node (no-op when no UIA client is listening).
    pub fn notify_focus_changed(&self) {
        // SAFETY: `UiaClientsAreListening` is a lock-free Win32 status query.
        if !unsafe { UiaClientsAreListening().as_bool() } {
            return;
        }
        let focused = {
            let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .find(|entry| entry.node.focused)
                .map(|entry| entry.node.runtime_id)
        };
        if let Some(runtime_id) = focused {
            let child: IRawElementProviderSimple = ChildNodeProvider {
                hwnd: self.hwnd,
                nodes: self.nodes.clone(),
                root: self.provider.clone(),
                runtime_id,
            }
            .into();
            // SAFETY: `child` is a valid `IRawElementProviderSimple` for the focused element.
            let _ = unsafe { UiaRaiseAutomationEvent(&child, UIA_AutomationFocusChangedEventId) };
        }
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragmentRoot,
    IRawElementProviderFragment
)]
struct WindowRootProvider {
    hwnd: HWND,
    name: Arc<Mutex<String>>,
    automation_id: String,
    nodes: Arc<Mutex<Vec<A11yNodeSnapshot>>>,
}

impl WindowRootProvider_Impl {
    fn child_fragment(&self, runtime_id: i32) -> Result<IRawElementProviderFragment> {
        let root: IRawElementProviderSimple = self.to_interface();
        let child: IRawElementProviderFragment = ChildNodeProvider {
            hwnd: self.hwnd,
            nodes: self.nodes.clone(),
            root,
            runtime_id,
        }
        .into();
        Ok(child)
    }
}

impl IRawElementProviderSimple_Impl for WindowRootProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions(
            ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
        ))
    }

    fn GetPatternProvider(
        &self,
        _patternid: windows::Win32::UI::Accessibility::UIA_PATTERN_ID,
    ) -> Result<IUnknown> {
        Err(E_NOTIMPL.into())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        match propertyid {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(UIA_WindowControlTypeId.0)),
            UIA_NamePropertyId => {
                let name = self.name.lock().unwrap_or_else(|e| e.into_inner());
                Ok(VARIANT::from(BSTR::from(name.as_str())))
            }
            UIA_AutomationIdPropertyId => {
                Ok(VARIANT::from(BSTR::from(self.automation_id.as_str())))
            }
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => {
                Ok(VARIANT::from(true))
            }
            // Polite live region on the root so announcements surface cleanly.
            UIA_LiveSettingPropertyId => Ok(VARIANT::from(1_i32)),
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        // SAFETY: `self.hwnd` is the owning window handle for this UIA root provider.
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragmentRoot_Impl for WindowRootProvider_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let found = {
            let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .find(|entry| entry.node.contains(x, y))
                .map(|entry| entry.node.runtime_id)
        };
        match found {
            Some(id) => self.child_fragment(id),
            None => Ok(self.to_interface()),
        }
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        let focused = {
            let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .find(|entry| entry.node.focused)
                .map(|entry| entry.node.runtime_id)
        };
        match focused {
            Some(id) => self.child_fragment(id),
            None => Ok(self.to_interface()),
        }
    }
}

impl IRawElementProviderFragment_Impl for WindowRootProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let id = match direction {
            NavigateDirection_FirstChild => guard.first().map(|entry| entry.node.runtime_id),
            NavigateDirection_LastChild => guard.last().map(|entry| entry.node.runtime_id),
            _ => None,
        };
        drop(guard);
        match id {
            Some(runtime_id) => self.child_fragment(runtime_id),
            None => Err(windows::core::Error::empty()),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        // Root HWND providers return an empty/null runtime ID; Windows supplies the HWND ID.
        Ok(std::ptr::null_mut())
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        let mut rect = RECT::default();
        // SAFETY: `rect` is a valid out-pointer; `GetWindowRect` returns screen bounds.
        let _ = unsafe { GetWindowRect(self.hwnd, &mut rect) };
        Ok(UiaRect {
            left: f64::from(rect.left),
            top: f64::from(rect.top),
            width: f64::from((rect.right - rect.left).max(0)),
            height: f64::from((rect.bottom - rect.top).max(0)),
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IInvokeProvider,
    IToggleProvider,
    IRangeValueProvider
)]
struct ChildNodeProvider {
    hwnd: HWND,
    nodes: Arc<Mutex<Vec<A11yNodeSnapshot>>>,
    root: IRawElementProviderSimple,
    runtime_id: i32,
}

impl ChildNodeProvider {
    fn snapshot(&self) -> Option<A11yNodeSnapshot> {
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|entry| entry.node.runtime_id == self.runtime_id)
            .cloned()
    }

    fn range_value(&self) -> Result<A11yRangeValue> {
        self.snapshot()
            .and_then(|entry| entry.range_value)
            .ok_or_else(|| HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into())
    }

    fn sibling(&self, runtime_id: i32) -> IRawElementProviderFragment {
        ChildNodeProvider {
            hwnd: self.hwnd,
            nodes: self.nodes.clone(),
            root: self.root.clone(),
            runtime_id,
        }
        .into()
    }

    fn post_invoke(&self) {
        // SAFETY: Posting `MSG_UIA_INVOKE` to the owning window routes activation onto the UI thread.
        unsafe {
            let _ = PostMessageW(
                Some(self.hwnd),
                MSG_UIA_INVOKE,
                WPARAM(self.runtime_id as usize),
                LPARAM(0),
            );
        }
    }
}

impl IRawElementProviderSimple_Impl for ChildNodeProvider_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions(
            ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0,
        ))
    }

    fn GetPatternProvider(
        &self,
        patternid: windows::Win32::UI::Accessibility::UIA_PATTERN_ID,
    ) -> Result<IUnknown> {
        let Some(entry) = self.snapshot() else {
            return Err(E_NOTIMPL.into());
        };
        if patternid == UIA_RangeValuePatternId && entry.range_value.is_some() {
            let range: IRangeValueProvider = self.to_interface();
            return Ok(range.into());
        }
        let node = entry.node;
        if patternid == UIA_InvokePatternId
            && matches!(node.role, A11yRole::Button | A11yRole::TabItem)
        {
            let inv: IInvokeProvider = self.to_interface();
            return Ok(inv.into());
        }
        if patternid == UIA_TogglePatternId && node.toggled.is_some() {
            let tog: IToggleProvider = self.to_interface();
            return Ok(tog.into());
        }
        Err(E_NOTIMPL.into())
    }

    fn GetPropertyValue(&self, propertyid: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let Some(entry) = self.snapshot() else {
            return Ok(VARIANT::default());
        };
        let node = entry.node;
        match propertyid {
            UIA_ControlTypePropertyId => Ok(VARIANT::from(node.role.control_type_id())),
            UIA_NamePropertyId => Ok(VARIANT::from(BSTR::from(node.name.as_str()))),
            UIA_AutomationIdPropertyId => {
                Ok(VARIANT::from(BSTR::from(node.automation_id.as_str())))
            }
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => {
                Ok(VARIANT::from(true))
            }
            UIA_IsEnabledPropertyId => Ok(VARIANT::from(node.enabled)),
            UIA_IsOffscreenPropertyId => Ok(VARIANT::from(node.offscreen)),
            UIA_IsKeyboardFocusablePropertyId => {
                Ok(VARIANT::from(node.enabled && node.role != A11yRole::Text))
            }
            UIA_HasKeyboardFocusPropertyId => Ok(VARIANT::from(node.focused)),
            UIA_ToggleToggleStatePropertyId => {
                let state = match node.toggled {
                    Some(true) => ToggleState_On.0,
                    _ => ToggleState_Off.0,
                };
                Ok(VARIANT::from(state))
            }
            UIA_ValueValuePropertyId => match node.value_text {
                Some(text) => Ok(VARIANT::from(BSTR::from(text.as_str()))),
                None => Ok(VARIANT::default()),
            },
            _ => Ok(VARIANT::default()),
        }
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(windows::core::Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for ChildNodeProvider_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        if direction == NavigateDirection_Parent {
            return self.root.cast();
        }
        let guard = self.nodes.lock().unwrap_or_else(|e| e.into_inner());
        let pos = guard
            .iter()
            .position(|entry| entry.node.runtime_id == self.runtime_id);
        let neighbor = match (pos, direction) {
            (Some(i), NavigateDirection_NextSibling) => {
                guard.get(i + 1).map(|entry| entry.node.runtime_id)
            }
            (Some(i), NavigateDirection_PreviousSibling) if i > 0 => {
                guard.get(i - 1).map(|entry| entry.node.runtime_id)
            }
            _ => None,
        };
        drop(guard);
        match neighbor {
            Some(id) => Ok(self.sibling(id)),
            None => Err(windows::core::Error::empty()),
        }
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let ids = [UiaAppendRuntimeId as i32, self.runtime_id];
        // SAFETY: Creates a 2-element `VT_I4` SAFEARRAY owned by the UIA caller.
        unsafe {
            let sa = SafeArrayCreateVector(VT_I4, 0, ids.len() as u32);
            if sa.is_null() {
                return Err(windows::core::Error::empty());
            }
            for (idx, value) in ids.iter().enumerate() {
                let i = idx as i32;
                let _ = SafeArrayPutElement(sa, &i, (value as *const i32).cast());
            }
            Ok(sa)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(self
            .snapshot()
            .map(|entry| entry.node.uia_rect())
            .unwrap_or_default())
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        self.root.cast()
    }
}

impl IInvokeProvider_Impl for ChildNodeProvider_Impl {
    fn Invoke(&self) -> Result<()> {
        self.post_invoke();
        Ok(())
    }
}

impl IToggleProvider_Impl for ChildNodeProvider_Impl {
    fn Toggle(&self) -> Result<()> {
        self.post_invoke();
        Ok(())
    }

    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(match self.snapshot().and_then(|entry| entry.node.toggled) {
            Some(true) => ToggleState_On,
            _ => ToggleState_Off,
        })
    }
}

impl IRangeValueProvider_Impl for ChildNodeProvider_Impl {
    fn SetValue(&self, val: f64) -> Result<()> {
        let percent = validate_range_value(val)?;
        let entry = self
            .snapshot()
            .filter(|entry| entry.range_value.is_some())
            .ok_or(HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))?;
        if !entry.node.enabled {
            return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into());
        }
        // SAFETY: Posting integer payloads to the owning window routes the change to the UI thread.
        unsafe {
            PostMessageW(
                Some(self.hwnd),
                MSG_UIA_SET_VALUE,
                WPARAM(self.runtime_id as usize),
                LPARAM(isize::from(percent)),
            )
        }
    }

    fn Value(&self) -> Result<f64> {
        Ok(self.range_value()?.value)
    }

    fn IsReadOnly(&self) -> Result<BOOL> {
        self.range_value()?;
        Ok(false.into())
    }

    fn Maximum(&self) -> Result<f64> {
        Ok(self.range_value()?.maximum)
    }

    fn Minimum(&self) -> Result<f64> {
        Ok(self.range_value()?.minimum)
    }

    fn LargeChange(&self) -> Result<f64> {
        Ok(self.range_value()?.large_change)
    }

    fn SmallChange(&self) -> Result<f64> {
        Ok(self.range_value()?.small_change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n2_uia_provider_keeps_its_id_when_the_name_changes() {
        let host = UiaHost::new(
            HWND::default(),
            "Islora Ayarlar\u{131}",
            "IsloraSettingsRoot",
        );
        host.set_name("Islora Settings");
        let name = unsafe { host.provider.GetPropertyValue(UIA_NamePropertyId) }.unwrap();
        let id = unsafe { host.provider.GetPropertyValue(UIA_AutomationIdPropertyId) }.unwrap();
        assert_eq!(
            BSTR::try_from(&name).unwrap().to_string(),
            "Islora Settings"
        );
        assert_eq!(
            BSTR::try_from(&id).unwrap().to_string(),
            "IsloraSettingsRoot"
        );
    }

    fn quick_control_provider(
        role: A11yRole,
        range_value: Option<A11yRangeValue>,
    ) -> IRawElementProviderSimple {
        let host = UiaHost::new(HWND::default(), "Islora", "IsloraIslandRoot");
        host.update_node_snapshots(vec![A11yNodeSnapshot {
            node: A11yNode {
                runtime_id: 1,
                automation_id: "qc_volume".into(),
                name: "Volume".into(),
                role,
                left: 0.0,
                top: 0.0,
                width: 100.0,
                height: 20.0,
                enabled: true,
                offscreen: false,
                focused: false,
                toggled: None,
                value_text: None,
            },
            range_value,
        }]);
        let root: IRawElementProviderFragment = host.provider.cast().unwrap();
        unsafe { root.Navigate(NavigateDirection_FirstChild) }
            .unwrap()
            .cast()
            .unwrap()
    }

    #[test]
    fn uia_range_value_reports_slider_value() {
        let child = quick_control_provider(A11yRole::Slider, Some(A11yRangeValue::percent(42)));
        let pattern = unsafe { child.GetPatternProvider(UIA_RangeValuePatternId) }.unwrap();
        let range: IRangeValueProvider = pattern.cast().unwrap();
        assert_eq!(unsafe { range.Value() }.unwrap(), 42.0);
        assert_eq!(unsafe { range.Minimum() }.unwrap(), 0.0);
        assert_eq!(unsafe { range.Maximum() }.unwrap(), 100.0);
        assert_eq!(unsafe { range.SmallChange() }.unwrap(), 1.0);
        assert_eq!(unsafe { range.LargeChange() }.unwrap(), 10.0);
        assert!(!unsafe { range.IsReadOnly() }.unwrap().as_bool());
    }

    #[test]
    fn uia_range_value_keeps_fallback_button_invoke_only() {
        let child = quick_control_provider(A11yRole::Button, None);
        assert!(unsafe { child.GetPatternProvider(UIA_InvokePatternId) }.is_ok());
        assert!(unsafe { child.GetPatternProvider(UIA_RangeValuePatternId) }.is_err());
    }

    #[test]
    fn uia_range_value_rejects_invalid_slider_values() {
        for value in [-0.01, 100.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                validate_range_value(value).unwrap_err().code(),
                E_INVALIDARG
            );
        }
        assert_eq!(validate_range_value(0.0).unwrap(), 0);
        assert_eq!(validate_range_value(100.0).unwrap(), 100);
        assert_eq!(validate_range_value(42.5).unwrap(), 43);
    }

    #[test]
    fn uia_host_builds_and_hit_tests_nodes() {
        let host = UiaHost::new(HWND::default(), "Islora Ayarları", "IsloraSettingsRoot");
        host.update_nodes(vec![
            A11yNode {
                runtime_id: 1,
                automation_id: "tab_appearance".into(),
                name: "Görünüm".into(),
                role: A11yRole::TabItem,
                left: 10.0,
                top: 20.0,
                width: 120.0,
                height: 36.0,
                enabled: true,
                offscreen: false,
                focused: true,
                toggled: None,
                value_text: None,
            },
            A11yNode {
                runtime_id: 2,
                automation_id: "switch_idle".into(),
                name: "Boşta görünür ada".into(),
                role: A11yRole::Switch,
                left: 200.0,
                top: 80.0,
                width: 240.0,
                height: 42.0,
                enabled: true,
                offscreen: false,
                focused: false,
                toggled: Some(true),
                value_text: None,
            },
        ]);
        let nodes = host.nodes.lock().unwrap();
        assert_eq!(nodes.len(), 2);
        assert!(nodes[0].node.contains(50.0, 30.0));
        assert!(!nodes[0].node.contains(250.0, 90.0));
        assert!(nodes[1].node.contains(250.0, 90.0));
        assert_eq!(nodes[1].node.toggled, Some(true));
        // Non-UIA WM_GETOBJECT lparam is ignored cleanly.
        assert!(host.on_get_object(WPARAM(0), LPARAM(0)).is_none());
    }
}
