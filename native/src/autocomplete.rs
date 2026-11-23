use std::{
    cell::{Cell, RefCell},
    ptr,
    rc::Rc,
};
use windows::{
    core::{implement, GUID, HRESULT, PCWSTR, PWSTR},
    Win32::{
        Foundation::{E_OUTOFMEMORY, E_POINTER, HWND, S_FALSE, S_OK},
        System::Com::{
            CoCreateInstance, CoTaskMemAlloc, IEnumString, IEnumString_Impl, CLSCTX_INPROC_SERVER,
        },
        UI::Shell::{
            IAutoComplete2, ACO_AUTOAPPEND, ACO_AUTOSUGGEST, ACO_FILTERPREFIXES,
            ACO_UPDOWNKEYDROPSLIST,
        },
    },
};

#[implement(IEnumString)]
struct Words {
    source: Rc<RefCell<Vec<String>>>,
    index: Cell<usize>,
}
impl IEnumString_Impl for Words_Impl {
    fn Next(&self, count: u32, out: *mut PWSTR, fetched: *mut u32) -> HRESULT {
        if out.is_null() || (fetched.is_null() && count != 1) {
            return E_POINTER;
        }
        let words = self.source.borrow();
        let start = self.index.get().min(words.len());
        let n = (count as usize).min(words.len() - start);
        if !fetched.is_null() {
            unsafe { *fetched = 0 }
        }
        for (i, s) in words[start..start + n].iter().enumerate() {
            let wide: Vec<u16> = s.encode_utf16().chain(Some(0)).collect();
            unsafe {
                let p = CoTaskMemAlloc(wide.len() * 2) as *mut u16;
                if p.is_null() {
                    for j in 0..i {
                        windows::Win32::System::Com::CoTaskMemFree(Some((*out.add(j)).0.cast()));
                    }
                    return E_OUTOFMEMORY;
                }
                ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
                out.add(i).write(PWSTR(p));
            }
        }
        self.index.set(start + n);
        if !fetched.is_null() {
            unsafe { *fetched = n as u32 }
        }
        if n == count as usize {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn Reset(&self) -> windows::core::Result<()> {
        self.index.set(0);
        Ok(())
    }
    fn Skip(&self, count: u32) -> HRESULT {
        let end = self.index.get().saturating_add(count as usize);
        let len = self.source.borrow().len();
        self.index.set(end.min(len));
        if end <= len {
            S_OK
        } else {
            S_FALSE
        }
    }
    fn Clone(&self) -> windows::core::Result<IEnumString> {
        Ok(Words {
            source: self.source.clone(),
            index: self.index.clone(),
        }
        .into())
    }
}
pub struct Completion {
    shell: IAutoComplete2,
    pub source: Rc<RefCell<Vec<String>>>,
}
impl Completion {
    pub fn new(hwnd: isize) -> windows::core::Result<Self> {
        unsafe {
            let shell: IAutoComplete2 = CoCreateInstance(
                &GUID::from_u128(0x00bb2763_6a77_11d0_a535_00c04fd7d062),
                None,
                CLSCTX_INPROC_SERVER,
            )?;
            let source = Rc::new(RefCell::new(Vec::new()));
            let words: IEnumString = Words {
                source: source.clone(),
                index: Cell::new(0),
            }
            .into();
            shell.SetOptions(
                (ACO_AUTOSUGGEST.0
                    | ACO_AUTOAPPEND.0
                    | ACO_FILTERPREFIXES.0
                    | ACO_UPDOWNKEYDROPSLIST.0) as u32,
            )?;
            shell.Init(HWND(hwnd as _), &words, PCWSTR::null(), PCWSTR::null())?;
            Ok(Self { shell, source })
        }
    }
    pub fn enable(&self, on: bool) {
        let _ = unsafe { self.shell.Enable(on) };
    }
}
