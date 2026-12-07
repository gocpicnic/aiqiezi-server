/*
  crates/aiqiezi-server/src/cli_commands/shared.rs
  Copyright 2026 aiqiezi. All rights reserved.
  Use of this source code is governed by the AGPL-3.0
  license that can be found in the LICENSE file.
*/

use aiqiezi_proto::Response;
use serde::de::DeserializeOwned;

use crate::error::AppError;

pub(crate) fn response_data<T: DeserializeOwned>(response: &Response) -> Result<T, AppError> {
    let data = response
        .data
        .as_ref()
        .ok_or_else(|| AppError::Runtime(anyhow::anyhow!("response has no data")))?;
    serde_json::from_value(data.clone())
        .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))
}

pub(crate) fn print_local_response(response: Response) -> Result<(), AppError> {
    println!(
        "{}",
        serde_json::to_string(&response)
            .map_err(|error| AppError::Runtime(anyhow::Error::from(error)))?
    );

    if let Some(error) = response.error {
        return Err(AppError::LocalControl {
            code: error.code,
            message: error.message,
        });
    }
    Ok(())
}
