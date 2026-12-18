//! Opt-in stock MiTV LAN remote. This endpoint is not authenticated. No
//! discovery, arbitrary routes, redirects, write retries or background work.
use serde_json::{json, Value};
use std::{
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};

const DEADLINE: Duration = Duration::from_millis(1450);
const LIMIT: usize = 8192;
const PORT: u16 = 6095;
const NAME: &str = "/request?action=isalive";
const VOLUME: &str = "/controller?action=getvolume";
const SOURCES: &str = "/controller?action=getsources";
const UP: &str = "/controller?action=keyevent&keycode=volumeup";
const DOWN: &str = "/controller?action=keyevent&keycode=volumedown";

fn address(input: &str) -> Result<Ipv4Addr, String> {
    let addr: Ipv4Addr = input.parse().map_err(|_| "请输入局域网 IPv4 地址。")?;
    if !addr.is_private() || matches!(addr.octets()[3], 0 | 255) {
        return Err("仅允许已知的私有局域网地址。".into());
    }
    Ok(addr)
}

fn response_size(head: &[u8]) -> Result<usize, String> {
    let head = std::str::from_utf8(head).map_err(|_| "局域网响应头无效。")?;
    let mut lines = head.split("\r\n");
    if !lines.next().is_some_and(|s|s.starts_with("HTTP/1.1 200 ") || s.starts_with("HTTP/1.0 200 ")) {
        return Err("显示器没有返回 HTTP 200。".into());
    }
    let mut size = None;
    for line in lines {
        let (key, val) = line.split_once(':').ok_or("局域网响应头格式无效。")?;
        if key.eq_ignore_ascii_case("transfer-encoding") || key.eq_ignore_ascii_case("content-encoding"){
            return Err("不接受分块或压缩响应。".into());
        }
        if key.eq_ignore_ascii_case("content-length") {
            if size.is_some(){return Err("重复的响应长度。".into());}
            size = Some(val.trim().parse::<usize>().map_err(|_| "无效的响应长度。")?);
        }
    }
    size.filter(|n| *n > 0 && *n <= LIMIT).ok_or_else(||"缺少有效的响应长度。".into())
}

fn request(addr: Ipv4Addr, route: &'static str, guard: &dyn Fn()->bool) -> Result<Value,String> {
    let until = Instant::now() + DEADLINE;
    let mut stream = TcpStream::connect_timeout(&SocketAddr::from((addr,PORT)),DEADLINE)
        .map_err(|_|"无法连接显示器局域网遥控。")?;
    let remaining = || until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or("局域网请求超时。");
    stream.set_write_timeout(Some(remaining()?)).map_err(|_|"无法设置请求时限。")?;
    if !guard(){return Err("连接已失效，请重新读取。".into());}
    write!(stream,"GET {route} HTTP/1.1\r\nHost: {addr}:{PORT}\r\nConnection: close\r\n\r\n")
        .map_err(|_|"无法发送局域网请求。")?;
    let mut data = Vec::new();
    let mut body = None;
    let mut buf = [0;1024];
    loop {
        stream.set_read_timeout(Some(remaining()?)).map_err(|_|"无法设置读取时限。")?;
        let n = stream.read(&mut buf).map_err(|_|"显示器未返回完整响应。")?;
        if n == 0 || data.len() + n > LIMIT * 2{return Err("局域网响应不完整或过大。".into());}
        data.extend_from_slice(&buf[..n]);
        if body.is_none() {
            if let Some(i) = data.windows(4).position(|v|v==b"\r\n\r\n") {
                if i > LIMIT{return Err("局域网响应头过大。".into());}
                body=Some((i+4,response_size(&data[..i])?));
            } else if data.len()>LIMIT {return Err("局域网响应头过大。".into());}
        }
        if let Some((start,size))=body {
            if data.len()>=start+size {
                if data.len()!=start+size{return Err("局域网响应包含多余数据。".into());}
                let reply:Value=serde_json::from_slice(&data[start..]).map_err(|_|"显示器未返回有效 JSON。")?;
                if reply.get("status").and_then(Value::as_i64)!=Some(0){return Err("显示器没有接受局域网请求。".into());}
                return Ok(reply);
            }
        }
    }
}

fn device_name(reply: &Value) -> Result<&str,String> {
    reply.pointer("/data/devicename").and_then(Value::as_str)
        .filter(|name| name.len()<=128 && !name.chars().any(char::is_control) &&
            name.to_ascii_lowercase().contains("redmi g pro 27u"))
        .ok_or_else(||"未识别到 REDMI G Pro 27U，未更改设备。".into())
}
fn volume(reply: &Value) -> Result<u64,String> {
    let data=reply.get("data").ok_or("显示器未报告音量。")?;
    if data.get("maxVolume").and_then(Value::as_u64)!=Some(100) ||
        data.get("stream").and_then(Value::as_str)!=Some("music") {
        return Err("显示器未报告兼容的音量范围。".into());
    }
    data.get("volume").and_then(Value::as_u64).filter(|n|*n<=100)
        .ok_or_else(||"显示器音量值无效。".into())
}
fn source_ids(reply: &Value) -> Vec<u64> {
    let values=reply.pointer("/data/sourceList").and_then(Value::as_array)
        .filter(|s|s.len()<=32);
    [29,23,24].into_iter().filter(|id| values.is_some_and(|s|
        s.iter().any(|row|row.get("sourceId").and_then(Value::as_u64)==Some(*id)))).collect()
}
pub fn inspect(ip: &str, guard: impl Fn()->bool) -> Result<Value,String> {
    let ip=address(ip)?;
    let name=request(ip,NAME,&guard)?;
    let name=device_name(&name)?;
    let level=volume(&request(ip,VOLUME,&guard)?)?;
    let sources=source_ids(&request(ip,SOURCES,&guard)?);
    if sources.is_empty(){return Err("未读到可识别的输入源。".into())}
    Ok(json!({"name":name,"volume":level,"sources":sources}))
}

fn change_with(
    expected_name: &str, expected: u64, up: bool, guard: &dyn Fn()->bool,
    mut fetch: impl FnMut(&'static str)->Result<Value,String>,
) -> Result<u64,String> {
    if expected > 100 || up && expected==100 || !up && expected==0 {
        return Err("音量已到边界，未发送按键。".into());
    }
    if device_name(&fetch(NAME)?)?!=expected_name ||
        volume(&fetch(VOLUME)?)?!=expected || !guard(){
        return Err("设备或音量已改变，请重新读取。".into());
    }
    let uncertain="无法确认音量是否改变，请从设备重新读取；不会重发。";
    // A timeout does not prove the device rejected the key. Never replay it.
    fetch(if up {UP} else {DOWN}).map_err(|_|uncertain)?;
    let fresh_name=fetch(NAME).map_err(|_|uncertain)?;
    if !guard() || device_name(&fresh_name).map_err(|_|uncertain)?!=expected_name {
        return Err(uncertain.into());
    }
    let actual=volume(&fetch(VOLUME).map_err(|_|uncertain)?).map_err(|_|uncertain)?;
    if !guard() || if up {actual<=expected} else {actual>=expected} {return Err(uncertain.into());}
    Ok(actual)
}
pub fn change_volume(ip:&str, name:&str, expected:u64, up:bool, guard:impl Fn()->bool)->Result<u64,String>{
    let ip=address(ip)?;
    change_with(name,expected,up,&guard,|route|request(ip,route,&guard))
}

/// A recognized short-range volume operation. The remote sends relative keys
/// only; this is not an absolute-set API. Read back every distinct step and
/// never reverse an overshoot or replay a possibly-delivered key.
pub const MAX_VOLUME_ADJUST: u64 = 8;
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(tag="outcome",rename_all="snake_case")]
pub enum VolumeTarget {
    Reached { volume: u64 },
    /// Last observed value before an interruption. Not a reliable current value.
    Stopped { last_read: Option<u64> },
}
fn target_with(
    name: &str, start: u64, target: u64, guard: &dyn Fn()->bool,
    mut fetch: impl FnMut(&'static str)->Result<Value,String>,
)->Result<VolumeTarget,String>{
    if start > 100 || target > 100 || start.abs_diff(target) > MAX_VOLUME_ADJUST {
        return Err("仅支持距当前音量 8 个百分点以内的目标，未发送按键。".into());
    }
    let mut now=start;
    let mut last_read=None;
    if start==target {
        if !guard() || device_name(&fetch(NAME)?)?!=name || volume(&fetch(VOLUME)?)?!=target || !guard() {
            return Err("设备或音量已改变，请重新读取。".into());
        }
        return Ok(VolumeTarget::Reached{volume:target});
    }
    let up=target>start;
    for _ in 0..start.abs_diff(target) {
        if !guard(){break;}
        // change_with rechecks target and prior state immediately before each key.
        let Ok(after)=change_with(name,now,up,guard,&mut fetch) else {break;};
        last_read=Some(after);
        if after==target {return Ok(VolumeTarget::Reached{volume:after});}
        if (up && after>target)||(!up && after<target) {break;}
        now=after;
    }
    Ok(VolumeTarget::Stopped{last_read})
}
pub fn set_volume_target(ip:&str,name:&str,expected:u64,target:u64,guard:impl Fn()->bool)->Result<VolumeTarget,String>{
    let ip=address(ip)?;
    let until=Instant::now()+Duration::from_secs(8);
    let within_budget=||guard()&&Instant::now()<until;
    target_with(name,expected,target,&within_budget,|route|request(ip,route,&within_budget))
}

#[cfg(test)]
mod tests {
    use super::*;
    const MODEL:&str="客厅 REDMI G Pro 27U";
    fn name()->Value{json!({"status":0,"data":{"devicename":MODEL}})}
    fn level(v:u64)->Value{json!({"status":0,"data":{"volume":v,"maxVolume":100,"stream":"music"}})}
    #[test]
    fn only_private_literal_targets_and_bounded_responses(){
        for v in ["localhost","8.8.8.8","127.0.0.1","192.168.2.25:6095","192.168.2.255"]{assert!(address(v).is_err());}
        assert!(address("192.168.2.25").is_ok());
        assert_eq!(response_size(b"HTTP/1.1 200 OK\r\nServer: MiTV\r\nContent-Length: 90").unwrap(),90);
        for v in ["HTTP/1.1 302 Found\r\nContent-Length: 90","HTTP/1.1 200 OK\r\nContent-Length: 999999","HTTP/1.1 200 OK\r\nContent-Length: 9\r\nContent-Length: 9","HTTP/1.1 200 OK\r\nContent-Length: 9\r\nTransfer-Encoding: chunked"] {
            assert!(response_size(v.as_bytes()).is_err());
        }
        assert_eq!(source_ids(&json!({"data":{"sourceList":[{"sourceId":24},{"sourceId":29},{"sourceId":30}]}})),vec![29,24]);
    }
    #[test]
    fn one_key_then_independent_readback(){
        let mut routes=vec![];
        let mut replies=[name(),level(50),json!({"status":0}),name(),level(49)].into_iter();
        assert_eq!(change_with(MODEL,50,false,&||true,|r|{routes.push(r);Ok(replies.next().unwrap())}),Ok(49));
        assert_eq!(routes,[NAME,VOLUME,DOWN,NAME,VOLUME]);
    }
    #[test]
    fn volume_target_checks_fresh_state_before_each_distinct_key(){
        use std::cell::Cell;
        let vol=Cell::new(50); let mut routes=vec![];
        let r=target_with(MODEL,50,53,&||true,|r| {
            routes.push(r);
            Ok(match r {
                NAME=>name(),VOLUME=>level(vol.get()),
                UP=>{vol.set(vol.get()+1);json!({"status":0})},_=>panic!()
            })
        });
        assert_eq!(r,Ok(VolumeTarget::Reached{volume:53}));
        assert_eq!(routes,[NAME,VOLUME,UP,NAME,VOLUME].repeat(3));
    }
    #[test]
    fn volume_target_stops_on_overshoot_timeout_stale_or_expired_guard(){
        use std::cell::Cell;
        for case in 0..5 {
            let actual=Cell::new(if case==2{51}else{50});
            let count=Cell::new(0);
            let r=target_with(MODEL,50,53,&||case!=3||count.get()==0,|r|match r{
                NAME=>Ok(name()),VOLUME=>Ok(level(actual.get())),
                UP=>{
                    count.set(count.get()+1);
                    if case==1 {return Err("timeout".into());}
                    if case==4 && count.get()>1{return Err("timeout after last seen state".into());}
                    actual.set(if case==0{54}else{actual.get()+1});
                    Ok(json!({"status":0}))
                }, _=>panic!("must not reverse the volume")
            });
            let last_read=match case {0=>Some(54),4=>Some(51),_=>None};
            assert_eq!(r,Ok(VolumeTarget::Stopped{last_read}));
            assert_eq!(count.get(),match case {2=>0,4=>2,_=>1});
        }
    }
    #[test]
    fn volume_target_rejects_large_moves_and_noop_reads_without_a_key(){
        assert!(target_with(MODEL,50,59,&||true,|_|panic!("out of scope")).is_err());
        assert_eq!(target_with(MODEL,51,51,&||true,|r|match r{NAME=>Ok(name()),VOLUME=>Ok(level(51)),_=>panic!()}),
            Ok(VolumeTarget::Reached{volume:51}));
    }
    #[test]
    fn stale_read_or_ambiguous_write_never_replays(){
        for (initial, expected_routes) in [(51,vec![NAME,VOLUME]),(50,vec![NAME,VOLUME,UP])] {
            let mut routes=vec![];
            let res=change_with(MODEL,50,true,&||true,|r|{
                routes.push(r);
                match r {NAME=>Ok(name()),VOLUME=>Ok(level(initial)),UP=>Err("timeout".into()),_=>panic!()}
            });
            assert!(res.is_err());assert_eq!(routes,expected_routes);
        }
    }
}
