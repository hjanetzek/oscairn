// SPDX-License-Identifier: AGPL-3.0-or-later
// A small parser for the default sheredom flags used by hosts/common/Json.h.
// Containers live on an explicit heap stack; malformed input never indexes past the input.

use super::{Member, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrayState {
    FirstOrEnd,
    Value,
    CommaOrEnd,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ObjectState {
    FirstOrEnd,
    KeyRequired,
    Colon,
    Value,
    CommaOrEnd,
}

enum Frame {
    Array { items: Vec<Value>, state: ArrayState },
    Object { members: Vec<Member>, key: Option<Vec<u8>>, state: ObjectState },
}

struct Parser<'a> {
    text: &'a [u8],
    pos: usize,
}

pub fn parse(text: &[u8]) -> Result<Value, super::ParseError> {
    parse_inner(text).map_err(|_| super::ParseError)
}

fn parse_inner(text: &[u8]) -> Result<Value, ()> {
    let mut parser = Parser { text, pos: 0 };
    let mut stack = Vec::new();
    let mut root = None;
    parser.value(&mut stack, &mut root)?;
    while !stack.is_empty() {
        parser.advance(&mut stack, &mut root)?;
    }
    parser.whitespace();
    if parser.pos != text.len() {
        return Err(());
    }
    let value = root.ok_or(())?;
    if !value.is_object() && !value.is_array() {
        return Err(());
    }
    Ok(value)
}

impl Parser<'_> {
    fn whitespace(&mut self) {
        while self.pos < self.text.len() && matches!(self.text[self.pos], b' ' | b'\t' | b'\r' | b'\n') {
            self.pos += 1;
        }
    }

    fn consume(&mut self, byte: u8) -> bool {
        if self.pos < self.text.len() && self.text[self.pos] == byte {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn value(&mut self, stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
        self.whitespace();
        match self.text.get(self.pos).copied() {
            Some(b'{') => {
                self.pos += 1;
                stack.push(Frame::Object { members: Vec::new(), key: None, state: ObjectState::FirstOrEnd });
                Ok(())
            }
            Some(b'[') => {
                self.pos += 1;
                stack.push(Frame::Array { items: Vec::new(), state: ArrayState::FirstOrEnd });
                Ok(())
            }
            Some(_) => {
                let value = self.scalar()?;
                complete(value, stack, root)
            }
            None => Err(()),
        }
    }

    fn scalar(&mut self) -> Result<Value, ()> {
        match self.text.get(self.pos).copied() {
            Some(b'"') => self.string().map(Value::string),
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Value::boolean(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Value::boolean(false))
            }
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Value::void())
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(()),
        }
    }

    fn literal(&mut self, literal: &[u8]) -> Result<(), ()> {
        if self.text.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(())
        }
    }

    fn string(&mut self) -> Result<Vec<u8>, ()> {
        if !self.consume(b'"') {
            return Err(());
        }
        let mut out = Vec::new();
        while let Some(&c) = self.text.get(self.pos) {
            match c {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                0 | b'\t' | b'\r' | b'\n' => return Err(()),
                b'\\' => {
                    self.pos += 1;
                    let escaped = *self.text.get(self.pos).ok_or(())?;
                    self.pos += 1;
                    match escaped {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => self.unicode(&mut out)?,
                        _ => return Err(()),
                    }
                }
                _ => {
                    out.push(c);
                    self.pos += 1;
                }
            }
        }
        Err(())
    }

    fn hex4(&self, at: usize) -> Result<u32, ()> {
        let mut value = 0u32;
        for i in 0..4 {
            let c = *self.text.get(at + i).ok_or(())?;
            let digit = match c {
                b'0'..=b'9' => u32::from(c - b'0'),
                b'a'..=b'f' => u32::from(c - b'a') + 10,
                b'A'..=b'F' => u32::from(c - b'A') + 10,
                _ => return Err(()),
            };
            value = (value << 4) | digit;
        }
        Ok(value)
    }

    fn unicode(&mut self, out: &mut Vec<u8>) -> Result<(), ()> {
        let at = self.pos;
        let mut codepoint = self.hex4(at)?;
        self.pos += 4;
        if (0xd800..=0xdbff).contains(&codepoint) {
            if self.text.get(self.pos..self.pos + 2) != Some(b"\\u") {
                return Err(());
            }
            let low = self.hex4(self.pos + 2)?;
            if !(0xdc00..=0xdfff).contains(&low) {
                return Err(());
            }
            codepoint = 0x10000 + ((codepoint - 0xd800) << 10) + (low - 0xdc00);
            self.pos += 6;
        } else if (0xdc00..=0xdfff).contains(&codepoint) {
            return Err(());
        }
        let ch = char::from_u32(codepoint).ok_or(())?;
        let mut encoded = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut encoded).as_bytes());
        Ok(())
    }

    fn number(&mut self) -> Result<Value, ()> {
        let start = self.pos;
        self.consume(b'-');
        match self.text.get(self.pos).copied() {
            Some(b'0') => {
                self.pos += 1;
                if self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    return Err(());
                }
            }
            Some(b'1'..=b'9') => {
                while self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    self.pos += 1;
                }
            }
            _ => return Err(()),
        }
        if self.consume(b'.') {
            if !self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                return Err(());
            }
            while self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
        }
        if self.text.get(self.pos).is_some_and(|c| matches!(c, b'e' | b'E')) {
            self.pos += 1;
            if self.text.get(self.pos).is_some_and(|c| matches!(c, b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                return Err(());
            }
            while self.text.get(self.pos).is_some_and(u8::is_ascii_digit) {
                self.pos += 1;
            }
        }
        if self.pos < self.text.len() && !matches!(self.text[self.pos], b' ' | b'\t' | b'\r' | b'\n' | b'}' | b',' | b']') {
            return Err(());
        }
        Ok(Value::number(&self.text[start..self.pos]))
    }

    fn advance(&mut self, stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
        match stack.last() {
            Some(Frame::Array { state, .. }) => self.array_step(*state, stack, root),
            Some(Frame::Object { state, .. }) => self.object_step(*state, stack, root),
            None => Err(()),
        }
    }

    fn array_step(&mut self, state: ArrayState, stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
        self.whitespace();
        match state {
            ArrayState::FirstOrEnd => {
                if self.consume(b']') {
                    return finish_array(stack, root);
                }
                if let Some(Frame::Array { state, .. }) = stack.last_mut() {
                    *state = ArrayState::Value;
                }
                self.value(stack, root)
            }
            ArrayState::Value => self.value(stack, root),
            ArrayState::CommaOrEnd => {
                if self.consume(b']') {
                    return finish_array(stack, root);
                }
                if !self.consume(b',') {
                    return Err(());
                }
                if let Some(Frame::Array { state, .. }) = stack.last_mut() {
                    *state = ArrayState::Value;
                }
                self.value(stack, root)
            }
        }
    }

    fn object_step(&mut self, state: ObjectState, stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
        self.whitespace();
        match state {
            ObjectState::FirstOrEnd | ObjectState::KeyRequired => {
                if state == ObjectState::FirstOrEnd && self.consume(b'}') {
                    return finish_object(stack, root);
                }
                let key = self.string()?;
                if let Some(Frame::Object { key: slot, state, .. }) = stack.last_mut() {
                    *slot = Some(key);
                    *state = ObjectState::Colon;
                }
                Ok(())
            }
            ObjectState::Colon => {
                if !self.consume(b':') {
                    return Err(());
                }
                if let Some(Frame::Object { state, .. }) = stack.last_mut() {
                    *state = ObjectState::Value;
                }
                self.value(stack, root)
            }
            ObjectState::Value => self.value(stack, root),
            ObjectState::CommaOrEnd => {
                if self.consume(b'}') {
                    return finish_object(stack, root);
                }
                if !self.consume(b',') {
                    return Err(());
                }
                if let Some(Frame::Object { state, .. }) = stack.last_mut() {
                    *state = ObjectState::KeyRequired;
                }
                Ok(())
            }
        }
    }
}

fn complete(value: Value, stack: &mut [Frame], root: &mut Option<Value>) -> Result<(), ()> {
    match stack.last_mut() {
        Some(Frame::Array { items, state }) if *state == ArrayState::Value => {
            items.push(value);
            *state = ArrayState::CommaOrEnd;
            Ok(())
        }
        Some(Frame::Object { members, key, state }) if *state == ObjectState::Value => {
            let name = key.take().ok_or(())?;
            if let Some(existing) = members.iter_mut().find(|m| m.name == name) {
                existing.value = value;
            } else {
                members.push(Member { name, value });
            }
            *state = ObjectState::CommaOrEnd;
            Ok(())
        }
        Some(_) => Err(()),
        None => {
            if root.is_some() {
                Err(())
            } else {
                *root = Some(value);
                Ok(())
            }
        }
    }
}

fn finish_array(stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
    match stack.pop() {
        Some(Frame::Array { items, .. }) => complete(Value::array(items), stack, root),
        _ => Err(()),
    }
}

fn finish_object(stack: &mut Vec<Frame>, root: &mut Option<Value>) -> Result<(), ()> {
    match stack.pop() {
        Some(Frame::Object { members, .. }) => complete(Value::object(members), stack, root),
        _ => Err(()),
    }
}
