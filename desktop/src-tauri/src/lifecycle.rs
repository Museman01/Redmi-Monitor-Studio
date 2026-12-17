//! Invalidate device authorization and cached discovery across Windows power transitions.
use std::sync::atomic::{AtomicU64,Ordering};
static EPOCH:AtomicU64=AtomicU64::new(0);
pub fn epoch()->u64{EPOCH.load(Ordering::Acquire)}
pub fn invalidate(){EPOCH.fetch_add(1,Ordering::AcqRel);}
pub fn unchanged(previous:u64)->bool{epoch()==previous}
