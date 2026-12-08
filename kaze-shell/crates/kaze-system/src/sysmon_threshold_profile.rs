#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stat {
    CpuUsage,
    CpuTemp,
    CpuFreq,
    GpuTemp,
    GpuUsage,
    GpuVram,
    RamUsed,
    RamPct,
    SwapPct,
    DiskUsedPct,
    DiskUsed,
    DiskFreePct,
    DiskFree,
    NetRx,
    NetTx,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThresholdProfile {
    pub activity_default: f64,
    pub critical_default: f64,
    pub min_value: f64,
    pub max_value: f64,
    pub step: f64,
}

impl Default for ThresholdProfile {
    fn default() -> Self {
        Self {
            activity_default: 50.0,
            critical_default: 100.0,
            min_value: 0.0,
            max_value: 100.0,
            step: 1.0,
        }
    }
}

pub const fn threshold_profile(stat: Stat) -> ThresholdProfile {
    use Stat::*;
    let (activity_default, critical_default, max_value, step) = match stat {
        CpuUsage | GpuVram => (50.0, 90.0, 100.0, 1.0),
        CpuTemp | GpuTemp => (60.0, 85.0, 100.0, 1.0),
        CpuFreq => (2.5, 4.5, 8.0, 0.1),
        GpuUsage => (50.0, 95.0, 100.0, 1.0),
        RamUsed | RamPct => (60.0, 90.0, 100.0, 1.0),
        SwapPct => (20.0, 80.0, 100.0, 1.0),
        DiskUsedPct | DiskUsed | DiskFreePct | DiskFree => (80.0, 95.0, 100.0, 1.0),
        NetRx | NetTx => (1.0, 50.0, 100.0, 0.1),
    };
    ThresholdProfile {
        activity_default,
        critical_default,
        min_value: 0.0,
        max_value,
        step,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_metric_scales() {
        assert_eq!(
            threshold_profile(Stat::CpuFreq),
            ThresholdProfile {
                activity_default: 2.5,
                critical_default: 4.5,
                min_value: 0.0,
                max_value: 8.0,
                step: 0.1
            }
        );
        assert_eq!(
            threshold_profile(Stat::DiskUsed),
            threshold_profile(Stat::DiskFreePct)
        );
        assert_eq!(threshold_profile(Stat::NetRx).activity_default, 1.0);
    }
}
