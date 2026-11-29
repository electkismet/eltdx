//! The stock service exposes files through the ordinary HQ resource commands.
//! Custom MAC endpoints retain the original file command family.
use super::{commands, decode, FileMeta};
use crate::{Error, ErrorKind, Result};
use eltdx_protocol::commands::resources::{BlockMetaRequest, FileContentRequest};
use std::net::SocketAddr;

#[derive(Clone, Copy)]
pub(crate) enum FileService {
    Mac,
    Hq,
}

impl FileService {
    pub fn select(endpoints: &[SocketAddr], filename: &str) -> Self {
        if endpoints
            .iter()
            .all(|endpoint| endpoint.port() == super::config::MAC_PORT)
            && filename.is_ascii()
            && filename.len() <= 40
        {
            Self::Hq
        } else {
            Self::Mac
        }
    }

    pub fn metadata_request(self, filename: &str, offset: u32) -> Result<commands::MacRequest> {
        match self {
            Self::Mac => commands::file_meta_request(filename, offset),
            Self::Hq => {
                let frame = BlockMetaRequest::new(filename)
                    .map_err(Error::from_protocol)?
                    .frame(0);
                commands::build_request(frame.msg_type, &frame.data, commands::STANDARD_HEAD_FLAG)
            }
        }
    }

    pub fn metadata(self, body: &[u8]) -> Result<FileMeta> {
        match self {
            Self::Mac => decode::file_meta(body),
            Self::Hq => {
                let meta = eltdx_protocol::commands::resources::parse_block_meta_payload(body)
                    .map_err(Error::from_protocol)?;
                let mut hash = [0; 32];
                hash.copy_from_slice(&body[5..37]);
                Ok(FileMeta {
                    offset: 0,
                    size: meta.size,
                    flag: body[4] as i8,
                    hash,
                    tail: body[37..].to_vec(),
                })
            }
        }
    }

    pub fn chunk_request(
        self,
        filename: &str,
        index: u32,
        offset: u32,
        size: u32,
    ) -> Result<commands::MacRequest> {
        match self {
            Self::Mac => commands::download_chunk_request(filename, index, offset, size),
            Self::Hq => {
                let frame = FileContentRequest::new(filename, offset, size)
                    .map_err(Error::from_protocol)?
                    .frame(0);
                commands::build_request(frame.msg_type, &frame.data, commands::STANDARD_HEAD_FLAG)
            }
        }
    }

    pub fn chunk(
        self,
        body: &[u8],
        requested: u32,
        before_allocate: impl FnOnce(usize) -> Result<()>,
    ) -> Result<Vec<u8>> {
        match self {
            Self::Mac => {
                Ok(decode::download_chunk_with(body, requested, before_allocate)?.into_bytes())
            }
            Self::Hq => {
                let prefix: [u8; 4] = body
                    .get(..4)
                    .ok_or_else(|| {
                        Error::new(ErrorKind::Protocol, "HQ file chunk lacks its length")
                    })?
                    .try_into()
                    .map_err(|_| Error::new(ErrorKind::Protocol, "invalid HQ file length"))?;
                let length = u32::from_le_bytes(prefix) as usize;
                if length > requested as usize || body.len() != length + 4 {
                    return Err(Error::new(
                        ErrorKind::Protocol,
                        "HQ file chunk length differs from its payload or request",
                    ));
                }
                before_allocate(length)?;
                Ok(body[4..].to_vec())
            }
        }
    }

    pub fn payload_start(self) -> usize {
        match self {
            Self::Mac => 8,
            Self::Hq => 4,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_files_select_hq_commands_and_validate_chunk_lengths() -> Result<()> {
        let service = FileService::select(&["127.0.0.1:7709".parse().unwrap()], "zhb.zip");
        assert_eq!(service.metadata_request("zhb.zip", 0)?.command, 0x02c5);
        assert_eq!(service.chunk_request("zhb.zip", 1, 7, 3)?.command, 0x06b9);
        assert_eq!(
            service.chunk(&[3, 0, 0, 0, 1, 2, 3], 3, |_| Ok(()))?,
            vec![1, 2, 3]
        );
        assert!(service
            .chunk(&[4, 0, 0, 0, 1, 2, 3], 3, |_| Ok(()))
            .is_err());
        let custom = FileService::select(&["127.0.0.1:17709".parse().unwrap()], "zhb.zip");
        assert_eq!(custom.metadata_request("zhb.zip", 0)?.command, 0x1215);
        Ok(())
    }
}
