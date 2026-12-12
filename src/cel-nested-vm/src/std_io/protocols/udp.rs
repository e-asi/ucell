//! Passive UDP operations preserve one send/receive per datagram. Read an
//! extra byte so truncated application messages are reported as errors.
use super::{Context, Value};
use std::net::{IpAddr, SocketAddr};
use tokio::net::UdpSocket;

fn address(ip: &str, port: u64) -> Result<SocketAddr, String> {
    let ip: IpAddr = ip.parse().map_err(|_| "expected numeric IP address")?;
    Ok(SocketAddr::new(
        ip,
        u16::try_from(port).map_err(|_| "port outside 0..65535")?,
    ))
}

pub(super) async fn run(cx: &mut Context, op: &str, args: Vec<Value>) -> Result<Value, String> {
    match (op, args.as_slice()) {
        ("open", [Value::U64(port), Value::Text(ip)]) => {
            let socket = UdpSocket::bind(address(ip, *port)?)
                .await
                .map_err(|e| e.to_string())?;
            cx.insert(socket)
        }
        ("local_addr", [Value::U64(id)]) => {
            let addr = cx
                .get::<UdpSocket>(*id)?
                .local_addr()
                .map_err(|e| e.to_string())?;
            Ok(Value::Record(vec![
                Value::Text(addr.ip().to_string()),
                Value::U64(addr.port().into()),
            ]))
        }
        ("send", [Value::U64(id), Value::Text(ip), Value::U64(port), Value::Bytes(data)]) => {
            let size = cx
                .get::<UdpSocket>(*id)?
                .send_to(data, address(ip, *port)?)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Value::U64(size as u64))
        }
        ("recv", [Value::U64(id), Value::U64(requested)]) => {
            let socket = cx.get::<UdpSocket>(*id)?;
            let cap = cx.limit().min(65535);
            let limit = if *requested == 0 {
                cap
            } else {
                usize::try_from(*requested)
                    .ok()
                    .filter(|n| *n <= cap)
                    .ok_or("UDP receive limit exceeds byte budget")?
            };
            let mut data = vec![0; limit + 1];
            let (size, from) = socket
                .recv_from(&mut data)
                .await
                .map_err(|e| e.to_string())?;
            if size > limit {
                return Err("datagram exceeds receive limit".into());
            }
            data.truncate(size);
            Ok(Value::Record(vec![
                Value::Text(from.ip().to_string()),
                Value::U64(from.port().into()),
                Value::bytes(data),
            ]))
        }
        _ => Err("invalid UDP operation".into()),
    }
}
