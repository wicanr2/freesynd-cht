// SPDX-License-Identifier: GPL-3.0-or-later
//! 移植自 FreeSynd `utils/include/fs-utils/misc/seqmodel.h`。
//! 移植自 FreeSynd `utils/src/seqmodel.cpp`（Copyright (C) FreeSynd 作者群，見 AUTHORS）。
//!
//! C++ 版以 `void *` 傳遞元素、以裸指標登記監聽者。Rust 版改成：
//!
//! - [`SequenceModel`] 以關聯型別 `Element` 取代 `void *`，元素以值傳回（`Clone`），比較用 `PartialEq`。
//!   遊戲內的元素通常是型別化 id（見 ADR 0002）。
//! - 監聽者用 `Rc<RefCell<dyn ModelListener>>`，移除時以 `Rc::ptr_eq` 比對，等同 C++ 的指標比對。
//! - 範圍錯誤由 C++ 的 `std::range_error` 改成 [`RangeError`]。
//!
//! C++ 的 `VectorModel<T>` 假設 `T` 是指標，`getLabels` 對非空指標呼叫 `getName()`，空指標給空字串。
//! Rust 版以 [`Labeled`] 表達；`Option<T>` 已實作，`None` 的標籤為空字串。

use std::cell::RefCell;
use std::rc::Rc;
use thiserror::Error;

/// 索引超出範圍，對應 C++ 拋出的 `std::range_error`。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct RangeError(pub &'static str);

/// 監聽模型變化的物件。
pub trait ModelListener {
    /// 模型改變時由模型呼叫。
    fn handle_model_changed(&mut self);
}

/// 監聽者共用的型別。
pub type ListenerRef = Rc<RefCell<dyn ModelListener>>;

/// 監聽者清單，對應 C++ `SequenceModel` 的 `listeners_` 與 `addModelListener`、`removeModelListener`、`fireModelChanged`。
#[derive(Default)]
pub struct ModelListeners {
    listeners: Vec<ListenerRef>,
    fired: u64,
}

impl ModelListeners {
    pub fn new() -> Self {
        ModelListeners::default()
    }

    /// 加入監聽者。
    pub fn add_model_listener(&mut self, listener: ListenerRef) {
        self.listeners.push(listener);
    }

    /// 移除第一個與 `listener` 指向同一物件的監聽者；找不到就什麼也不做。
    pub fn remove_model_listener(&mut self, listener: &ListenerRef) {
        if let Some(pos) = self.listeners.iter().position(|l| Rc::ptr_eq(l, listener)) {
            self.listeners.remove(pos);
        }
    }

    /// 通知所有監聽者模型已改變。
    pub fn fire_model_changed(&mut self) {
        self.fired += 1;
        // 複製一份清單，監聽者在回呼中增減監聽者時不會影響這一輪的迭代
        let snapshot: Vec<ListenerRef> = self.listeners.clone();
        for l in snapshot {
            l.borrow_mut().handle_model_changed();
        }
    }

    /// 監聽者數量。
    pub fn len(&self) -> usize {
        self.listeners.len()
    }

    pub fn is_empty(&self) -> bool {
        self.listeners.is_empty()
    }

    /// 到目前為止發出過幾次變更通知，供沒有登記監聽者的呼叫端以輪詢方式偵測變化。
    pub fn change_count(&self) -> u64 {
        self.fired
    }
}

/// 有顯示標籤的元素。對應 C++ 對元素呼叫 `getName()`。
pub trait Labeled {
    fn label(&self) -> String;
}

impl<T: Labeled> Labeled for Option<T> {
    fn label(&self) -> String {
        match self {
            Some(v) => v.label(),
            None => String::new(),
        }
    }
}

/// 有序元素集合的模型。
pub trait SequenceModel {
    type Element: Clone + PartialEq;

    /// 為每個元素加入一個標籤字串到 `labels` 尾端。
    fn get_labels(&self, labels: &mut Vec<String>);
    /// 取得指定位置的元素。
    fn get_element(&self, i: u32) -> Result<Self::Element, RangeError>;
    /// 元素所在的行號，找不到回傳 -1。
    fn get_line_for_element(&self, element: &Self::Element) -> i32;
    /// 元素數量。
    fn size(&self) -> usize;
    /// 移除所有元素。
    fn clear(&mut self);
}

/// 以 `Vec` 實作的 [`SequenceModel`]。
pub struct VectorModel<T> {
    elements: Vec<T>,
    listeners: ModelListeners,
}

impl<T> Default for VectorModel<T> {
    fn default() -> Self {
        VectorModel {
            elements: Vec::new(),
            listeners: ModelListeners::new(),
        }
    }
}

impl<T: Clone + PartialEq + Labeled> VectorModel<T> {
    pub fn new() -> Self {
        VectorModel::default()
    }

    /// 監聽者清單。
    pub fn listeners(&mut self) -> &mut ModelListeners {
        &mut self.listeners
    }

    /// 加入監聽者。
    pub fn add_model_listener(&mut self, listener: ListenerRef) {
        self.listeners.add_model_listener(listener);
    }

    /// 移除監聽者。
    pub fn remove_model_listener(&mut self, listener: &ListenerRef) {
        self.listeners.remove_model_listener(listener);
    }

    /// 在尾端加入元素。
    pub fn add(&mut self, item: T) {
        self.elements.push(item);
        self.listeners.fire_model_changed();
    }

    /// 取代指定位置的元素。C++ 不檢查範圍（越界為未定義行為），Rust 版越界回傳錯誤且不通知。
    pub fn set_at(&mut self, index: u32, item: T) -> Result<(), RangeError> {
        match self.elements.get_mut(index as usize) {
            Some(slot) => {
                *slot = item;
                self.listeners.fire_model_changed();
                Ok(())
            }
            None => Err(RangeError("Index")),
        }
    }

    /// 在指定位置插入，後面的元素往後移。
    ///
    /// C++ 的迴圈只在 `index < size()` 時才找得到位置，所以 `index == size()`（接在尾端）也會拋 `range_error`，這裡照搬。
    pub fn insert_at(&mut self, index: u32, item: T) -> Result<(), RangeError> {
        if (index as usize) < self.elements.len() {
            self.elements.insert(index as usize, item);
            self.listeners.fire_model_changed();
            Ok(())
        } else {
            Err(RangeError("Index"))
        }
    }

    /// 移除指定位置的元素。
    pub fn remove(&mut self, index: u32) -> Result<(), RangeError> {
        if (index as usize) < self.elements.len() {
            self.elements.remove(index as usize);
            self.listeners.fire_model_changed();
            Ok(())
        } else {
            Err(RangeError("Index"))
        }
    }

    /// 取得指定位置的元素。
    pub fn get(&self, index: u32) -> Result<T, RangeError> {
        self.elements
            .get(index as usize)
            .cloned()
            .ok_or(RangeError("Erreur"))
    }
}

impl<T: Clone + PartialEq + Labeled> SequenceModel for VectorModel<T> {
    type Element = T;

    fn get_labels(&self, labels: &mut Vec<String>) {
        labels.extend(self.elements.iter().map(Labeled::label));
    }

    fn get_element(&self, i: u32) -> Result<T, RangeError> {
        self.get(i)
    }

    fn get_line_for_element(&self, element: &T) -> i32 {
        self.elements
            .iter()
            .position(|e| e == element)
            .map_or(-1, |i| i as i32)
    }

    fn size(&self) -> usize {
        self.elements.len()
    }

    fn clear(&mut self) {
        self.elements.clear();
        self.listeners.fire_model_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, PartialEq, Debug)]
    struct Named(&'static str);

    impl Labeled for Named {
        fn label(&self) -> String {
            self.0.to_string()
        }
    }

    struct Counter {
        count: u32,
    }

    impl ModelListener for Counter {
        fn handle_model_changed(&mut self) {
            self.count += 1;
        }
    }

    fn counter() -> (Rc<RefCell<Counter>>, ListenerRef) {
        let c = Rc::new(RefCell::new(Counter { count: 0 }));
        let l: ListenerRef = c.clone();
        (c, l)
    }

    #[test]
    fn add_get_size_and_labels() {
        let mut m: VectorModel<Option<Named>> = VectorModel::new();
        m.add(Some(Named("a")));
        m.add(None);
        m.add(Some(Named("c")));
        assert_eq!(m.size(), 3);
        assert_eq!(m.get(0), Ok(Some(Named("a"))));
        assert_eq!(m.get_element(1), Ok(None));
        assert_eq!(m.get(3), Err(RangeError("Erreur")));
        let mut labels = vec!["x".to_string()];
        m.get_labels(&mut labels);
        assert_eq!(labels, ["x", "a", "", "c"]);
        assert_eq!(m.get_line_for_element(&Some(Named("c"))), 2);
        assert_eq!(m.get_line_for_element(&Some(Named("zzz"))), -1);
        assert_eq!(m.get_line_for_element(&None), 1);
    }

    #[test]
    fn insert_set_remove_follow_cpp_rules() {
        let mut m: VectorModel<Named> = VectorModel::new();
        m.add(Named("a"));
        m.add(Named("c"));
        m.insert_at(1, Named("b")).unwrap();
        assert_eq!(m.get(1), Ok(Named("b")));
        assert_eq!(m.size(), 3);
        // C++ 只在 index < size 時找得到位置：接在尾端也拋錯
        assert_eq!(m.insert_at(3, Named("d")), Err(RangeError("Index")));
        m.set_at(0, Named("A")).unwrap();
        assert_eq!(m.get(0), Ok(Named("A")));
        assert_eq!(m.set_at(9, Named("x")), Err(RangeError("Index")));
        m.remove(0).unwrap();
        assert_eq!(m.get(0), Ok(Named("b")));
        assert_eq!(m.remove(2), Err(RangeError("Index")));
        m.clear();
        assert_eq!(m.size(), 0);
    }

    #[test]
    fn listeners_are_notified_on_change() {
        let mut m: VectorModel<Named> = VectorModel::new();
        let (c1, l1) = counter();
        let (c2, l2) = counter();
        m.add_model_listener(l1.clone());
        m.add_model_listener(l2);
        m.add(Named("a")); // 1
        m.add(Named("b")); // 2
        m.set_at(0, Named("z")).unwrap(); // 3
        m.insert_at(0, Named("y")).unwrap(); // 4
        m.remove(0).unwrap(); // 5
        m.clear(); // 6
        assert_eq!(c1.borrow().count, 6);
        assert_eq!(c2.borrow().count, 6);
        assert_eq!(m.listeners().change_count(), 6);
        // 失敗的操作不通知
        let _ = m.set_at(5, Named("q"));
        let _ = m.remove(5);
        assert_eq!(c1.borrow().count, 6);
        // 移除之後不再收到通知
        m.remove_model_listener(&l1);
        m.add(Named("n"));
        assert_eq!(c1.borrow().count, 6);
        assert_eq!(c2.borrow().count, 7);
        assert_eq!(m.listeners().len(), 1);
        // 移除沒登記過的監聽者不出錯
        m.remove_model_listener(&l1);
        assert!(!m.listeners().is_empty());
    }
}
