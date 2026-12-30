use super::*;
use lensweft_connections::{SavedConnection, StoreError};

impl Studio {
    pub(super) fn saved_web_connections(&self) -> Result<Vec<SavedConnection>, StoreError> {
        #[cfg(test)]
        if let Some(fake) = &self.fake_web {
            return Ok(fake.connections.clone());
        }
        #[cfg(windows)]
        {
            lensweft_connections::WindowsStore.list()
        }
        #[cfg(not(windows))]
        {
            Err(StoreError::Missing)
        }
    }
}
