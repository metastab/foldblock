use serde::Deserialize;

use crate::error::{Result, StorageError};
use crate::model::SmartHealth;

#[derive(Debug, Deserialize)]
struct RawSmartCtl {
    #[serde(default)]
    device: Option<RawSmartDevice>,
    #[serde(default)]
    model_name: Option<String>,
    #[serde(default)]
    scsi_model_name: Option<String>,
    #[serde(default)]
    serial_number: Option<String>,
    #[serde(default)]
    smart_status: Option<RawSmartStatus>,
    #[serde(default)]
    temperature: Option<RawTemperature>,
    #[serde(default)]
    power_on_time: Option<RawPowerOnTime>,
    #[serde(default)]
    nvme_smart_health_information_log: Option<RawNvmeLog>,
    #[serde(default)]
    ata_smart_attributes: Option<RawAtaTable>,
    #[serde(default)]
    smartctl: Option<RawSmartMeta>,
}

#[derive(Debug, Deserialize)]
struct RawSmartDevice {
    name: Option<String>,
    protocol: Option<String>,
    #[serde(rename = "type")]
    dev_type: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawSmartStatus {
    passed: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct RawTemperature {
    current: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct RawPowerOnTime {
    hours: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawNvmeLog {
    critical_warning: Option<u64>,
    temperature: Option<i64>,
    percentage_used: Option<u8>,
    media_errors: Option<u64>,
    power_on_hours: Option<u64>,
    available_spare: Option<u8>,
    available_spare_threshold: Option<u8>,
}

#[derive(Debug, Deserialize)]
struct RawAtaTable {
    #[serde(default)]
    table: Vec<RawAtaAttr>,
}

#[derive(Debug, Deserialize)]
struct RawAtaAttr {
    id: u16,
    name: Option<String>,
    value: Option<u64>,
    raw: Option<RawAtaRaw>,
}

#[derive(Debug, Deserialize)]
struct RawAtaRaw {
    value: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct RawSmartMeta {
    #[serde(default)]
    messages: Vec<RawSmartMessage>,
}

#[derive(Debug, Deserialize)]
struct RawSmartMessage {
    string: Option<String>,
    severity: Option<String>,
}

pub fn parse_smartctl_json(device_fallback: &str, json_str: &str) -> Result<SmartHealth> {
    let raw: RawSmartCtl = serde_json::from_str(json_str).map_err(|e| StorageError::Parse {
        context: "smartctl JSON".to_string(),
        message: e.to_string(),
    })?;

    let device = raw
        .device
        .as_ref()
        .and_then(|d| d.name.clone())
        .unwrap_or_else(|| device_fallback.to_string());
    let protocol = raw
        .device
        .as_ref()
        .and_then(|d| d.protocol.clone().or_else(|| d.dev_type.clone()));
    let model_name = raw.model_name.or(raw.scsi_model_name);

    let mut warnings = Vec::new();
    if let Some(meta) = &raw.smartctl {
        for msg in &meta.messages {
            if let Some(text) = &msg.string {
                let sev = msg.severity.as_deref().unwrap_or("info");
                if sev == "error" || sev == "warning" {
                    warnings.push(text.clone());
                }
            }
        }
    }

    let passed = raw
        .smart_status
        .as_ref()
        .and_then(|s| s.passed)
        .unwrap_or(false);
    let mut temperature_celsius = raw.temperature.as_ref().and_then(|t| t.current);
    let mut power_on_hours = raw.power_on_time.as_ref().and_then(|p| p.hours);
    let mut nvme_percentage_used = None;
    let mut wear_level_remaining_pct = None;
    let mut media_errors = None;

    if let Some(nvme) = &raw.nvme_smart_health_information_log {
        if temperature_celsius.is_none() {
            temperature_celsius = nvme.temperature;
        }
        if power_on_hours.is_none() {
            power_on_hours = nvme.power_on_hours;
        }
        if let Some(pct_used) = nvme.percentage_used {
            nvme_percentage_used = Some(pct_used);
            wear_level_remaining_pct = Some(100u8.saturating_sub(pct_used.min(100)));
            if pct_used >= 90 {
                warnings.push(format!("NVMe endurance wear at {pct_used}%"));
            }
        }
        media_errors = nvme.media_errors;
        if nvme.media_errors.unwrap_or(0) > 0 {
            warnings.push(format!(
                "NVMe reported {} media/data integrity error(s)",
                nvme.media_errors.unwrap_or(0)
            ));
        }
        if nvme.critical_warning.unwrap_or(0) > 0 {
            warnings.push(format!(
                "NVMe critical_warning bitmask: {:#x}",
                nvme.critical_warning.unwrap_or(0)
            ));
        }
        if let (Some(spare), Some(thresh)) = (nvme.available_spare, nvme.available_spare_threshold)
        {
            if spare <= thresh {
                warnings.push(format!(
                    "NVMe available spare ({spare}%) at or below threshold ({thresh}%)"
                ));
            }
        }
    }

    if let Some(ata) = &raw.ata_smart_attributes {
        for attr in &ata.table {
            let raw_val = attr.raw.as_ref().and_then(|r| r.value);
            match attr.id {
                9 if power_on_hours.is_none() => power_on_hours = raw_val,
                194 | 190 if temperature_celsius.is_none() => {
                    temperature_celsius = raw_val.map(|v| (v & 0xff) as i64);
                }
                177 | 231 | 233 if wear_level_remaining_pct.is_none() => {
                    if let Some(v) = attr.value {
                        if v <= 100 {
                            wear_level_remaining_pct = Some(v as u8);
                        }
                    }
                }
                5 | 187 | 197 | 198 => {
                    if let Some(v) = raw_val {
                        if v > 0 {
                            let label = attr.name.as_deref().unwrap_or("ATA_Error_Attr");
                            warnings.push(format!("{label} (ID {}) = {v}", attr.id));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    if let Some(temp) = temperature_celsius {
        if temp >= 75 {
            warnings.push(format!("High drive temperature: {temp}°C"));
        }
    }

    Ok(SmartHealth {
        device,
        model_name,
        serial_number: raw.serial_number,
        protocol,
        passed,
        temperature_celsius,
        power_on_hours,
        nvme_percentage_used,
        wear_level_remaining_pct,
        media_errors,
        warnings,
    })
}

#[cfg(target_os = "windows")]
pub fn read_windows_smart(device_or_kname: &str) -> Result<SmartHealth> {
    crate::windows::read_windows_smart(device_or_kname)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NVME_SMART_FIXTURE: &str = r#"{
      "json_format_version": [1, 0],
      "smartctl": {
        "exit_status": 0,
        "messages": []
      },
      "device": {
        "name": "/dev/nvme0",
        "info_name": "/dev/nvme0",
        "type": "nvme",
        "protocol": "NVMe"
      },
      "model_name": "Micron_2400_MTFDKBA512QFM",
      "serial_number": "24414B86E3B0",
      "smart_status": {
        "passed": true
      },
      "temperature": {
        "current": 41
      },
      "power_on_time": {
        "hours": 842
      },
      "nvme_smart_health_information_log": {
        "critical_warning": 0,
        "temperature": 41,
        "available_spare": 100,
        "available_spare_threshold": 10,
        "percentage_used": 3,
        "power_on_hours": 842,
        "media_errors": 0
      }
    }"#;

    #[test]
    fn parses_nvme_smart_json() {
        let smart = parse_smartctl_json("/dev/nvme0n1", NVME_SMART_FIXTURE).expect("parse");
        assert!(smart.passed);
        assert_eq!(smart.protocol.as_deref(), Some("NVMe"));
        assert_eq!(smart.temperature_celsius, Some(41));
        assert_eq!(smart.power_on_hours, Some(842));
        assert_eq!(smart.nvme_percentage_used, Some(3));
        assert_eq!(smart.wear_level_remaining_pct, Some(97));
        assert!(smart.warnings.is_empty());
    }
}
