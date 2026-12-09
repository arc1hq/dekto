//! Font fixtures and [`TestFont`], a hand-written table-directory patcher for hostile
//! inputs. Shared by the face-check and font-set tests; it shares no code with the
//! production reader or writer.

use super::{FaceInfo, FontError, check};

pub(super) const FIRA_MONO: &[u8] =
    include_bytes!("../../../../fixtures/fonts/FiraMono-Medium.ttf");
pub(super) const INTER: &[u8] = include_bytes!("../../../../fixtures/fonts/Inter-Regular.ttf");
pub(super) const NOTO_HEBREW: &[u8] =
    include_bytes!("../../../../fixtures/fonts/NotoSansHebrew.ttf");
pub(super) const GARAMOND_ITALIC: &[u8] =
    include_bytes!("../../../../fixtures/fonts/EBGaramond12-Italic.otf");

/// Byte offsets of fields the tests patch, from the start of their table.
pub(super) const OS2_WEIGHT: usize = 4;
pub(super) const OS2_FS_SELECTION: usize = 62;
pub(super) const HEAD_MAC_STYLE: usize = 44;
pub(super) const POST_ITALIC_ANGLE: usize = 4;

/// A copy of a font whose table directory the test reads and patches by hand.
pub(super) struct TestFont(pub(super) Vec<u8>);

impl TestFont {
    pub(super) fn new(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }

    pub(super) fn u16_at(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.0[at], self.0[at + 1]])
    }

    pub(super) fn u32_at(&self, at: usize) -> u32 {
        u32::from_be_bytes(self.0[at..at + 4].try_into().unwrap())
    }

    pub(super) fn set_u16(&mut self, at: usize, value: u16) {
        self.0[at..at + 2].copy_from_slice(&value.to_be_bytes());
    }

    pub(super) fn set_u32(&mut self, at: usize, value: u32) {
        self.0[at..at + 4].copy_from_slice(&value.to_be_bytes());
    }

    pub(super) fn tags(&self) -> Vec<[u8; 4]> {
        (0..usize::from(self.u16_at(4)))
            .map(|index| self.0[12 + 16 * index..16 + 16 * index].try_into().unwrap())
            .collect()
    }

    pub(super) fn record(&self, tag: &[u8]) -> usize {
        let index = self
            .tags()
            .iter()
            .position(|each| each[..] == *tag)
            .unwrap();
        12 + 16 * index
    }

    pub(super) fn offset(&self, tag: &[u8]) -> usize {
        self.u32_at(self.record(tag) + 8) as usize
    }

    pub(super) fn table(&self, tag: &[u8]) -> &[u8] {
        let record = self.record(tag);
        let offset = self.u32_at(record + 8) as usize;
        let length = self.u32_at(record + 12) as usize;
        &self.0[offset..offset + length]
    }

    pub(super) fn set_table_u16(&mut self, tag: &[u8], at: usize, value: u16) {
        let offset = self.offset(tag);
        self.set_u16(offset + at, value);
    }

    pub(super) fn retag(&mut self, from: &[u8], to: &[u8]) {
        let record = self.record(from);
        self.0[record..record + 4].copy_from_slice(to);
    }

    /// Appends `table` and points `tag`'s record at it.
    pub(super) fn replace(&mut self, tag: &[u8], table: &[u8]) {
        while !self.0.len().is_multiple_of(4) {
            self.0.push(0);
        }
        let record = self.record(tag);
        let offset = u32::try_from(self.0.len()).unwrap();
        self.0.extend_from_slice(table);
        self.set_u32(record + 8, offset);
        self.set_u32(record + 12, u32::try_from(table.len()).unwrap());
    }

    pub(super) fn check(&self) -> Result<FaceInfo, FontError> {
        check(&self.0)
    }
}
