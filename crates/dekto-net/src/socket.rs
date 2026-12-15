//! The client side of WebSocket (RFC 6455) without any I/O: [`codec`] turns bytes into
//! messages and messages into frames, and [`handshake`] writes the request head and judges
//! the answer (WEB-SOCKET).
//!
//! Both are pure functions of bytes. What has to be random, the handshake's nonce and one
//! masking key per frame, is passed in by the caller. Everything a server sends is
//! untrusted: no byte sequence panics, and nothing is allocated because a length was
//! announced, only as bytes arrive.

mod codec;
mod handshake;
