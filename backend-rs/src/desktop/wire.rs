use serde_json::Value;
use std::io::{self, Read, Write};

const LIMIT: usize = 72 * 1024 * 1024;

pub fn read(input: &mut impl Read) -> io::Result<Value> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if !(1..=LIMIT).contains(&size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "无效的本机消息长度",
        ));
    }
    let mut payload = vec![0; size];
    input.read_exact(&mut payload)?;
    Ok(serde_json::from_slice(&payload)?)
}

pub fn write(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let payload = serde_json::to_vec(value)?;
    if payload.len() > LIMIT {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "本机消息过大"));
    }
    output.write_all(&(payload.len() as u32).to_be_bytes())?;
    output.write_all(&payload)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn message_boundary() {
        let value = serde_json::json!({"id":3,"text":"本地\n消息"});
        let mut bytes = Vec::new();
        write(&mut bytes, &value).unwrap();
        assert_eq!(read(&mut bytes.as_slice()).unwrap(), value);
        assert!(read(&mut &bytes[..bytes.len() - 1]).is_err());
        assert!(read(&mut [255; 4].as_slice()).is_err());
    }
}
