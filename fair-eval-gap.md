# 公平评估缺口（fair-eval-gap）

以下 M1 条件仅适用于旧 inventory 实验。新订单程序的[三引擎测量](.scratch/2026-12-16-resource/issues.md)在 WSL2 的 ext4 上分别记录客户端、服务进程和文件页驻留量。SQLite WAL FULL 保留默认自动检查点，PostgreSQL 使用同步提交，Flashdb 保留两次持久化屏障。仅比较已定义业务轨迹，未测物理掉电。固定写入量的文件对照显示内核 write_bytes 随文件大小和同步频率变化，不能据此给引擎的设备写放大排名。

## 已在脚本侧落实（`scripts/m1-controlled-run.sh`）

- `flock` 独占锁，避免并行测量互相干扰。
- block × rung × arm 分组设计。
- 记录 AC/EPP、CPU 频率、系统 load。
- cgroup 资源限制。
- sqlite WAL `autocheckpoint=0`（与 baseline 对齐节奏）。
- frozen seed 可复现。

## 仍缺的最小外部条件

1. **宿主 CPU 隔离 / 固频**：未 pin 核、未关闭 turbo、未关闭 SMT，跨 block 仍可能有频率漂移与邻居噪声。需在测量宿主上固定。
2. **与 baseline 同等的 durability / fsync 口径**：flashdb 与 baseline 的 fsync/durability 语义未逐项对齐，写入吞吐对比需在同等 durability 档位下比较。
3. **cost 指标需 native observations 许可**：未开启时 `cost_*`（cost_samples / cost_probes / cost_admissions / cost_evictions）恒为 0，任何 cost 结论都无效。
4. **跨机 cost 证据作废**：不同宿主机采到的 cost 数字不可横向比较。

## 使用限制

- 在上述 1–2 未落实前，吞吐/延迟对比只作方向性参考，不作胜负结论。
- 在上述 3–4 未落实前，不报任何 cost 结论。
- `docs/6_ARCHITECTURE.md:44-46` 明确 PhysicalStats 是观测而非性能主张。
