use crate::error::Result;
use crate::packet::{Decode, Encode, Packet};
use crate::reader::Reader;
use crate::writer::WriteExt;

/// Serverbound, Status state, ID 0x00. Has no fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusRequest;

impl Packet for StatusRequest {
    const ID: i32 = 0x00;
}

impl Decode for StatusRequest {
    fn decode(_: &mut Reader<'_>) -> Result<Self> {
        Ok(Self)
    }
}

impl Encode for StatusRequest {
    fn encode(&self, _: &mut Vec<u8>) {}
}

/// Serverbound, Status state, ID 0x01.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PingRequest {
    pub payload: i64,
}

impl Packet for PingRequest {
    const ID: i32 = 0x01;
}

impl Decode for PingRequest {
    fn decode(r: &mut Reader<'_>) -> Result<Self> {
        Ok(Self { payload: r.read_i64()? })
    }
}

impl Encode for PingRequest {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.payload);
    }
}

/// Clientbound, Status state, ID 0x00. Carries the server list JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusResponse {
    pub json: String,
}

impl Packet for StatusResponse {
    const ID: i32 = 0x00;
}

impl Encode for StatusResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_string(&self.json);
    }
}

/// Clientbound, Status state, ID 0x01. Echoes the ping payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PongResponse {
    pub payload: i64,
}

impl Packet for PongResponse {
    const ID: i32 = 0x01;
}

impl Encode for PongResponse {
    fn encode(&self, out: &mut Vec<u8>) {
        out.write_i64(self.payload);
    }
}
