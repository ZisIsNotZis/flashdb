[English](README.md) | **简体中文** | [项目看板](dashboard.html)

<p align="center"><img src="assets/logo.svg" alt="flashdb" width="200"></p>

# flashdb

*一个单机数据库原型：用清楚的 API 一次表达完整业务意图，让存储表示和执行方式跟随访问模式。*

目标允许同时维护多种物理表示，并按实际访问模式选择。现在已经实现通用依赖读取、带类型的原子写入程序、就绪批量的组提交，以及第一版从重复读取中形成的辅助访问路径；有界成本控制器、排序覆盖布局、逻辑游标分页和就绪调用模式适配也已实现。任意混合读写图仍不在当前版本内，净收益和容量评估正在进行。

这是研究原型。[本机订单对照](.scratch/2026-12-16-orders/issues.md)中，Flashdb 单客户端逐笔提交的累计耗时分别为 SQLite 的 1.555 倍和 PostgreSQL 的 2.045 倍（WSL2，配对中位比）。历史重复读稳态的 3.13 倍加速来自与自身扫描路径的比较。[构建与复用成本](.scratch/2026-12-16-horizon/issues.md)受内存和负载影响。参见[当前目标](docs/2_GOAL.md)、[路线图](docs/0_ROADMAP.md)和[接口](docs/7_INTERFACE.md)。

**它不适用于：** 生产数据、多节点部署和 SQL。旧 inventory 适配器仍然固定；新的通用入口是 `Database` / `flashdb-db`，下面旧实验的工作负载说明不限制新入口。

## Linux 和 Windows x86-64 快速开始

准备 Python 3.11 以上版本和本机 Rust 工具链，在仓库根目录执行
`python scripts/package-native.py`。脚本在新目录中按锁文件编译两个命令行程序，解压后验证下单、取消、重开库存与三表关联读取。解压 `target/native/` 中生成的 ZIP，按 `README.txt` 在新目录中试用。本次 Linux GNU 包需要 glibc 2.34 以上版本和 libgcc_s.so.1。另见 [Windows GNU 配置](scripts/native-source.md)。

执行 `python scripts/export-native.py` 可从当前工作区导出包含测试与夹具的源码包，不依赖 Git 暂存区。详见[构建和跨平台验证](.scratch/2026-12-16-native/issues.md)。双平台证明打包脚本仍是独立流程。

## 历史 Windows 测量（2026-11-13）

当时的 Rust/Cargo 和原生 PostgreSQL 工具位于 `%LOCALAPPDATA%/flashdb/tools`，不需要 WSL 或全局服务。
先在 PowerShell 当前进程允许脚本，再加载 `scripts/windows-dev-env.ps1`。
构建、单线程测试和三引擎功能比较的命令及证据位于[工单 94](.scratch/94-native-platform/issues.md)。
当时的完整原生工作区校验通过 426 项测试，源码和夹具在校验期间不变。
256 MiB 活跃载荷（配置页缓存的八倍）经过增长、删除再增长、热点替换、确认后终止及重开，
全部 65,536 个活跃身份和抽查载荷一致；采样进程私有内存峰值 47.3 MB，未测 OS 文件缓存。
这些是正确性和资源观察，不提供容量、Linux 性能或物理掉电结论。
[当时的验证记录](.scratch/95-windows-calibration/issues.md)保留复现命令、原始输出和失败记录。

同一份源码也已在真实 Linux 内核下通过 207 项相关测试，并运行两个静态 CLI 的业务示例。
Windows 创建的已学习布局可在 Linux 打开、修改、重开；当时的成本模式丢弃旧平台定价后按本地观测重建。当前版本会继续使用有效的未定价布局。
该验证使用单核、1 GiB 软件模拟虚拟机和内存文件系统，只证明运行与数据兼容，不代表 Linux 磁盘持久性或性能。

`examples/place-order-schema.json`、`place-order-seed.json`、`place-order.json` 是实际可运行的完整业务切片：
参数只写一次，多行库存检查/扣减、流水和订单在同一个原子块中提交；库存不足走缺货订单分支；随后返回关联读取结果。
`flashdb-db create|atomic|read|batch <实例目录> <JSON文件>` 执行单次调用。
`flashdb-session <实例目录>` 接受 JSONL 命令并保持实例打开，使连续请求能学习访问模式；关闭标准输入即退出。
返回查询失败与已提交写入分别报告，避免把已经成功的业务误当成未提交而重试。

`examples/server-priced-order-schema.json`、`server-priced-order-seed.json` 和
`server-priced-order.json` 进一步把读取库内价格、计算明细/订单金额、绑定新行身份放进同一个原子请求。
使用相同的 create/atomic 命令即可运行。库存不足先丢弃全部暂存修改，再执行条件分支；
计算、类型和资源错误不会被当成库存不足。六个库内定价业务调用、失败分支、返回值和最终状态
已与正常 SQLite/PG 事务核对一致；PG 每个完整调用执行一次服务端函数。

普通 `create` 使用事务 B 树底层，提供 32 MiB 页缓存、页重用和可恢复的分步覆盖布局；
`create-btree` 保留为显式别名，`create-legacy` 提供原 WAL/tile 格式。已有实例打开时保留其格式。会话支持 `--ram-budget=字节数`、`--no-disk-adaptation`
及 `--no-adaptation`，用于分别验证不同机制；`--disk-policy=cost|work` 和
`--group-policy=adaptive|ready|fixed16` 选择实验控制器及固定对照。[当前底层边界](docs/6_ARCHITECTURE.md)说明两种实现的语义与成本。

向会话发送 `{"op":"inspect"}`。结果里的 `adaptation.indexed_reads` 记录内存索引命中，
持久化布局还在构建时也可能命中。结合 `physical.ready`、`physical.rows_built`、
`physical.covering_reads` 和每次读取的 `work.<block>.access_path` 判断。
[默认实例实测](.scratch/2026-12-16-reuse/logs/counters.out)中，第 5 次读取命中内存，
第 43 次改用持久化覆盖索引，内存累计命中仍为 38。

短期使用可在新实例上试用 `--no-disk-adaptation`。把 4,096 次读取分给
[16 个连续会话](.scratch/2026-12-16-reuse/issues.md)时，默认策略六轮中赢了五轮，
文件长度接近两倍；单会话下收益不稳定。[持续到达](.scratch/2026-12-16-capacity/issues.md)
时，若能接受批量失败语义，可将已经到达的请求一起提交。

```powershell
Set-ExecutionPolicy -Scope Process Bypass
. ./scripts/windows-dev-env.ps1
cargo --config .scratch/94-native-platform/cargo-mirror.toml build --locked --offline --release --bin flashdb-db --bin flashdb-session
$instance = Join-Path $env:TEMP ('flashdb-order-' + [guid]::NewGuid().ToString('N'))
.\target\release\flashdb-db.exe create $instance examples/server-priced-order-schema.json
.\target\release\flashdb-db.exe atomic $instance examples/server-priced-order-seed.json
.\target\release\flashdb-db.exe atomic $instance examples/server-priced-order.json
.\target\release\flashdb-db.exe atomic $instance examples/cancel-priced-order.json
```
`cancel-priced-order.json` 读取库内订单明细，恢复库存（包括重复商品），并在同一次原子调用中
删除明细和订单。`read_many.max_rows` 要求取得完整集合；超限会整笔拒绝，不会只处理部分明细。


## 历史底层冒烟示例

从一次干净的克隆开始，Rust 1.98.1。下面的构建命令把 crate 源固定到 aliyun 镜像并加 `--offline`，这是仓库自己的运行脚本所用的封闭形式——不联网，也不依赖宿主机的 cargo 配置：

```sh
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      build --workspace --offline
./target/debug/flashdb-scale seed /tmp/flashdb-demo.db 20000 500 256
./target/debug/flashdb-scale verify /tmp/flashdb-demo.db 20000
./target/debug/flashdb-scale checkpoint /tmp/flashdb-demo.db
./target/debug/flashdb-scale tileinfo /tmp/flashdb-demo.db
```

后四行在被测量的那台机器上打印（有删节：`...` 表示省略的字段）：

```
phase=seed ok=true docs=20000 csn=40 ... write_amplification=1.207 docs_s_cumulative=29385
phase=verify ok=true csn=40 docs_a=10000 docs_b=10000 probes=40 gets=40 scans=6
phase=checkpoint ok=true csn_before=40 published=true csn=40 tiles=1 serving_memtable_entries=0
phase=tileinfo tile=tile-40.tile bytes=7033309 cutoff=40 entries=40000 page_size=4096 bloom_len=50024 dir_len=72468 fences=99 ...
```

这一段就是：一次带 WAL 的写入、一次读回校验、一次经持久 manifest 完成的 memtable→tile 发布，以及 tile 自己的格式报告。上面的每个数字都是命令的输出，不是别的什么测量。`seed` 会拒绝一个已有 WAL 的目录，所以重跑之前先删掉 `/tmp/flashdb-demo.db`。

构建命令无法重建的是 crate 本身。`--offline` 从不联网，所以缓存里必须已经有它们；在一个从未取过它们的缓存上，去掉 `--offline`，同样的固定形式会从镜像解析依赖（已用空的 `CARGO_HOME` 验证：工作区能构建）。它也既不构建 Python 测试环境（`cd harness && uv run --with pytest pytest`，需要 `uv`），也不重建那些被丢弃的测量实例与预置快照，也不做设备校准（需要 `fio` 和一块空闲的 NVMe）。

## 旧底层与实验工具

每一条都指向钉住它的代码路径或测试。

- **存储底座：** 按提交序号排序的版本化 `P`/`U`/`R` 键（`engine/src/keys.rs`）；CRC 分帧的 WAL，尾部被撕裂时截断，遇到 CRC 损坏的帧则直接失败（fail closed）（`engine/src/wal.rs`）；按块（per-block）原子提交。
- **持久性：** 每个提交组一次 `fdatasync`，由后台线程执行，上限 `MAX_PENDING_BARRIERS = 64`（`engine/src/engine.rs:44`；`engine/tests/group_commit.rs`、`engine/tests/batch_commit.rs`）。唯一性在发布时按请求检查，而不是在 validate 阶段（`engine/tests/request_commit.rs`、`engine/tests/constraints.rs`）。
- **Tile：** `FDBTILE3` 文件格式——按页划分、带 CRC 校验的数据块（每 tile 4 KiB–64 KiB，默认 4 KiB）、一份放在磁盘上且受 CRC 保护的 fence 目录、一个稀疏的内存索引（每个*目录块*只存一条引用）、可选的 bloom 段、superblock 与 trailer（`engine/src/tile.rs`；`engine/tests/tile_format.rs`、`engine/tests/tile_layout.rs`、`engine/tests/tile_read.rs`）。
- **Manifest：** 一个链式串起续页（continuation page）的 A/B 根，使 `MAX_TILES = 4096` 个活跃 tile 放得下；一页被撕裂就退回较旧的那份有效页，链结构损坏则失败（`engine/src/manifest.rs`；`engine/tests/manifest_engine.rs`、`engine/tests/partitioned_publish_cap.rs`）。
- **维护调用：** `maybe_checkpoint(max_wal_bytes)` 发布 memtable；`rotate_wal(max_wal_bytes)` 把已完全发布的 WAL 退休到 manifest 里指名的全新段上；`maybe_compact_shape` 在三种形态之一下合并有界 runs，触发条件是每区域的 `merge_min_tiles`；`compact()` 则按调用把整个活跃列表折叠成一个 tile（`engine/src/engine.rs`、`engine/src/wal.rs`；`engine/tests/multi_tile.rs`、`engine/tests/region_compaction.rs`、`engine/tests/merge_threshold.rs`）。
- **旧负载的专用访问路径：** `order_no → handles` 保留同一订单的全部流水；只有覆盖当前状态且候选集合完整、未超限时才能直接回答，过期或过宽则扫描。旧的单句柄提示接口仍保留。新的通用辅助路径在 `adaptive.rs` 中实现，二者不混称同一个学习器。
- **学习器可调的接口：** 每区域的 `page_size`、每区域的 `merge_min_tiles`，以及 `index_order_no` 开关，以一个 JSON 策略文件注入并按窗口重新读取（`engine/src/engine.rs` —— `LayoutPolicy`；`harness/flashdb_harness/layout_learner.py`）。策略本身不持久化：它只影响新 tile 和未来的合并，而读取方遵守每个 tile 自己存的页大小。
- **负载测试台：** 一个确定性的 inventory 生成器（SplitMix64、整数 Zipf），配字节冻结的 JSONL 夹具（`harness/flashdb_harness/generator.py`；`harness/tests/fixtures/`）；以及一个开环（open-loop）定速器，按声明速率发请求，并报告每请求的服务延迟与调度滞后（`engine/src/bin/flashdb-load.rs`）。

## 当前边界

每一条缺失都是一个带有后果的边界，而不是一个没人需要的功能。

- **没有掉电证明。** 一个完整但 CRC 损坏的帧会被拒绝，而不是被截断，这无法区分"外部把一条已确认的写截断了"与"一条未确认的写只写了一半"；外部那轮的记录只带声明的设置（`flashdb --group-requests 64`），没有实测的持久性字段（`.scratch/82-controlled-m1/runs/b1/rung-200/run-flashdb-declared.json`；`docs/9_IMPLEMENTATION.md` 的 `PLAN-powerloss-durability` 行）。
- **旧底层没有有界的恢复时间或内存承诺。** 打开时会流式读取每个活跃 tile 并与保留的 WAL 校验，所以打开时间随数据量线性增长，校验期间的峰值由保留的 WAL 后缀决定，而不是由某个目标决定（`engine/src/engine.rs` —— `open_impl`；其注释记录了在一个 118 MB 实例上 88 MB 的打开期峰值）。
- **后台维护仍未完成。** 新的 Database 在下一次写入/就绪组之前，按默认 64 MiB 保留 WAL 阈值执行前台检查点和轮换，并允许有界超调；这不等于精确 RSS 上限或低延迟保证。自动合并和孤儿文件回收尚缺。底层 Engine 仍由调用方驱动维护。
- **完整的任意混合请求图仍未完成。** 新接口已支持通用依赖读取、多行原子写入程序及返回读取；库内值/新行身份绑定、受检整数累加和可选引用约束已实现；通用混合 DAG、聚合算子、在线改模式、引用级联和客户端结果日志尚未实现。旧的四种 join 工作负载没有全部迁移重测。
- **没有多节点，没有第二个写者。** 一个进程、一个目录、一个写者。
- **旧区域策略不持久化。** 用不同的参数重开一个实例仍能正确服务已有 tile，只因为每个 tile 自带页大小；区域模式与策略表不是持久的（`docs/9_IMPLEMENTATION.md` 的 `PLAN-encoding-not-persisted` 行）。

## 架构

一个进程拥有一个目录。它从 WAL 恢复，通过 A/B manifest 找到活跃段和 tile。通用入口由 `model.rs` 的持久目录、`program.rs` 的业务程序和 `query.rs` 的依赖读取组成；旧库存基准继续使用固定适配器。写入落 memtable 并按组持久化；新的 Database 自动在安全组边界执行前台检查点/WAL 轮换。`adaptive.rs` 观察通用读取，在预算内收集完整辅助路径并随成功写入维护；旧库存负载的页大小、合并阈值和专用流水索引保留独立策略。旧底层后台合并调度仍未完成；新的事务 B 树底层已提供有界页缓存、页重用、可恢复排序覆盖布局和有界成本控制，成本模型的净收益仍需实测。

```
engine/               Rust crate：引擎本体，以及驱动它的三个二进制
  src/lib.rs          crate 根；Engine、请求路径、按块提交
  src/request.rs      适配层唯一接受的块图（cust → take）
  src/keys.rs         按提交序号排序的版本化 P/U/R 键
  src/wal.rs          CRC 分帧的预写日志：撕裂尾部截断，坏帧 fail closed
  src/memtable.rs     服务中的 memtable 与 memtable+tile 合并视图
  src/tile.rs         FDBTILE3：页、fence 目录、稀疏索引、bloom、superblock、trailer
  src/manifest.rs     A/B 根 manifest，续页链式串接（MAX_TILES = 4096）
  src/index.rs        派生的 order_no → handle，持久 base + 内存 delta
  src/readahead.rs    启动扫描预热与预读告警线程
  src/bin/            flashdb-scale（seed/verify/checkpoint/tileinfo）、flashdb-load、flashdb-replay
  tests/              钉住上述每条主张的集成测试
harness/              Python：确定性 inventory 生成器、开环定速器、KPI 仪器、计分
scripts/              M1/M5 的运行脚本与计分器，以及 check-docs.py
bench/                nvme-bench 与 0a-redo.sh —— 所有数字所处的设备校准
docs/                 分层的文档库：一层一个问题，按阅读顺序编号
.scratch/             测量记录——一个工单一个目录，多数带 issues.md
inbox/, mail/         本节点的信箱，以及它回复过的消息
```

Python 一侧从不链接引擎：`harness/` 写出字节冻结的 JSONL 轨迹和策略文件，`flashdb-load` 按声明速率开环接受该轨迹并为每个窗口写一条 JSON 记录（速率、服务与滞后分位数、字节数、索引决策），再由 `scripts/` 和 harness 的计分器把这些记录变成本文引用的表格。本文中的每个数字都能按路径追到这样一条记录；`docs/6_ARCHITECTURE.md` 拥有不变量与组件图，`docs/7_INTERFACE.md` 拥有契约，`docs/8_DETAIL.md` 拥有内部细节。

## 论点的现状

论点是：学出来的布局胜过一次声明好的布局。这里测的是两个不同的问题，只有第一个是有利的。

- **学习 vs 声明，内部，预研级（pilot grade）**（3 个种子加 1 次重复，12.25x 数据:内存实例，修订 `482e3a1`）：学习臂达到 +41.3% 到 +50.7% 的实测吞吐（中位 +47.6%），而噪声带约 4.0%；对抗性重组稳定在 0.933x 中位比值，获胜场景的重组为 0.767x；一次写尖峰损失约 8-9% 的容量，两臂都没能恢复。这不是预注册的 10 种子矩阵。记录：`.scratch/STATUS.md` §2。
- **验收，外部，输了**（`docs/2_GOAL.md` §0）：在 200 rps 下 `flashdb-declared` 维持了 5 个配对块中的 3 个，而 sqlite 维持 5/5，**postgres 18.6（Ubuntu 18.6-3build2）** 也是 5/5——最高维持水平之比为 0.5x。postgres 版本是那一臂从自己运行的服务器上读回的（`.scratch/82-controlled-m1/runs/b1/rung-200/run-postgres.json`、`postgres_settings.server_version`）；此后任何对比都要写明它测的是哪个版本，因为这台机器上的 postgres 会变，而从别的版本继承来的结论不算测量。低负载非劣性门以 1.001 的亏空通过，初始策略门也通过；3 倍优越性门因在单一提供水平下对任何一对结构上都不可达而被撤回。记录：`.scratch/82-controlled-m1/report.md` §5 与 `report.json`，修订 `51c69f3`。
- **那个 3/5 是规则无关的，不是临时读数。** 按已定的"只看滞后"规则（`sustained_primary`，`docs/2_GOAL.md` §1）重读，**45 条**已存块记录里 **0 条**、**47 条**已存 arm-run 里 **0 条**改变判定，因为没有任何 M1 窗口文件曾用服务上限计分（45 个文件里都是 `"service_ceiling_us": null`）——可用 `.scratch/87-m1-decided-rule/run.sh` 重算。所以无论如何读，这次输了都成立；反事实地打开服务上限会翻转 45 行中的 38 行，而且无法给两臂排序，因为设备自身的 fsync p99（9,821 us）就在上限之内。

这次失败被归因到一个缺陷而不是论点本身：派生的 `order_no` 索引原先只从 tile 构建，而在那个负载下 movements 还留在 memtable 里，所以它持有 0 条目，每个扫描请求都要付一次 5.6 MB 的全扫描（`docs/9_IMPLEMENTATION.md` 的 `T-83` 行；`.scratch/83-index-probe/issues.md`）。索引现在在 `8640a80` 从合并视图构建，由 `engine/tests/order_no_index.rs` 钉住，而这个缺陷已经**按每请求的工作量测量过**，而不是靠论证（`.scratch/84-index-defect-mechanism/issues.md`）：在一个按 M1 记录形态重建的追加密集实例上（156 个 tile、服务 memtable 里 2,785 条 movement、188 次扫描请求），索引持有 **2,785 条对应 2,785 行**，而修复前的构建是 **0**；**188 次扫描请求里 0 次**进入合并扫描（188 次索引查询、188 次交叉校验的点探针、同样 188 个答案）；每个扫描请求的 tile 字节从 **616,428** 降到 **0**（行还在 memtable 里时）或 **4,218**（行已落 tile 后）——按该记录的 0.047 扫描占比，每请求读字节 **42,240 → 13,466**，预测值是 43,298 → 13,460（`docs/6_ARCHITECTURE.md` §7 的 fix #1；*修复后*的数字偏差 0.05%，*修复前*的数字低 2.4%，因为重建 tile 的块填充是 3,951 B 而记录里是 4,096 B）。`engine/tests/index_defect_mechanism.rs` 钉住这一点，在修复前的代码上以 `left: 0, right: 2785` 失败。

200 rps 的对比是**未测量（unmeasured）**的。它是这个主张里唯一需要一台安静机器的部分；窗口按触发条件授予（`uptime` 的 loadavg 连续一分钟低于 2，且没有别的 agent 在写这棵树），而还没有任何配对块跑过，所以本仓库对这个修复**不声明任何吞吐数字**：站得住的是上面按每请求工作量的测量，以及下面的内部学习器结果。它不能在外部负载下重跑——`.scratch/83-index-probe/runs/` 里十二个探针文件的第一行都写着 `# INVALID - do not cite:`，原因正是这个，一次被争抢的配对测的是负载，而不是引擎。它的仪器是 `.scratch/89-m3b-paired-200/`：同一冻结轨迹上的两臂、从已提交规格重建轨迹与实例的链条、拒绝任何起始 loadavg 高于触发条件的臂的门，以及每臂一次摘要校验（digest-verified）的恢复。这道门在 2026-10-21 的 16 分钟里轮询 191 次，没有一次读数低于 2.0（最低 4.92），所以这个块在排队，这里没有任何东西是计时得来的。同类存储的借用机器仍是备选；笔记本不能替代，因为那 5.6 MB 的扫描是这台设备的性质。逐条状态见 `docs/0_ROADMAP.md` §M3 status（WP-2）。

## 开发

Rust 1.98.1，edition 2021；harness 用 Python 3.12。两个 `--config` 把 crate 源固定到 aliyun 镜像，`--offline` 禁止联网取包——这是仓库自己的运行脚本所用的封闭形式。修订 `24c94f2` 测得的套件结果：**339 passed, 0 failed, 0 ignored, 27 test binaries，无编译告警**；harness 单独测得 210 passed。`--offline` 需要热缓存（空的 `CARGO_HOME` 会在解析阶段失败，报 `no matching package named serde`）；不加那两个 `--config`，cargo 会对着 crates.io 而不是镜像解析。

```sh
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      build --workspace --offline
cargo --config 'source.crates-io.replace-with="aliyun"' \
      --config 'source.aliyun.registry="sparse+https://mirrors.aliyun.com/crates.io-index/"' \
      test --workspace --offline

cd harness && env -u VIRTUAL_ENV uv run --with pytest pytest -q     # 210 passed
python3 scripts/check-docs.py                     # 层名、来源分区、每一条 docs/ 引用
```

没有单独的 lint 或格式化配置：标准就是上面那套测试、编译无告警，以及 `scripts/check-docs.py` 退出码为 0。测量脚本（`scripts/m1-*.sh`、`scripts/scale-run.sh`、`scripts/m1-ladder-run.sh`）不属于这条标准——它们需要冻结轨迹、限内存的 cgroup、空闲的 NVMe，postgres 臂还需要由 `.scratch/90-m5-postgres-env/postgres-server.sh` 启动的容器；每一个都在 `docs/9_IMPLEMENTATION.md` 里连同证据记录。每条测量记录都写明它起始时的 loadavg，而在外部负载下取得的计时结论是无效而不是近似——`.scratch/83-index-probe/runs/` 里十二个标着 `# INVALID - do not cite:` 的文件，就是忽视这条规则的代价。

### 复现学习后的覆盖路径计时

从干净 clone 出发，有 Rust 和 Python 3 即可，不需要任何开关、不补源码、不预置实例——脚本自己用
`examples/place-order-schema.json` 播种实例，并在临时目录里工作：

```sh
cargo build --release --bins
python bench/learned-covering/measure_steady.py
```

Windows 上同样是 `cargo build --release --bins` 加 `python`；脚本自己找 `target/release`，
找不到时用 `--bin-dir` 指定。整跑约两分钟，逐轮与汇总打印两臂的分位数，以及学习臂累计客户端时间
反超未学习臂的那一次读，并把 `steady.json` 写进它的临时目录。`--rounds`、`--reads`、`--rows`、
`--work` 可改；默认值就是[可执行接口](docs/7_INTERFACE.md)里那组数字所用的。`engine/` 不因这个
脚本而重新编译或链接成别的东西。

`python bench/learned-covering/probe_scope.py` 在同一实例上回答相邻的几个问题：学成的投影会不会
被同形状的另一个字面值、更窄的 `select` 或更小的 `limit` 复用；重开与穿插更新后是否仍可用；
以及非选择性过滤条件会怎样；`python bench/learned-covering/probe_crash.py` 把「关会话」换成「杀掉进程」
再问同一批问题。`python bench/learned-covering/probe_reject.py` 单独隔离最后一条，
每十次读打印一次读路径与 `physical.*` 计数——[可执行接口](docs/7_INTERFACE.md)里的范围说明就来自
它的输出。两个脚本都不改默认值、不碰 `engine/`。

## 文档

文档按层归档：编号越小，文件越靠近*为什么*而不是*怎么做*，每个文件只拥有一层。按这个顺序读。

| 文件 | 作用 |
|---|---|
| `docs/1_PROBLEM.md` | 为什么这件事值得做：论点，以及已有工作已覆盖的部分。 |
| `docs/2_GOAL.md` | 标准线：外部对比、KPI 阶梯、内部目标，以及 v0 的范围内外。 |
| `docs/5_PRODUCT.md` | 学习器：它控制什么，一次提升如何被出资与证明，以及仍未决定的分叉。 |
| `docs/6_ARCHITECTURE.md` | 不变量、组件图，以及被归因到某个阶段的实测外部差距。 |
| `docs/7_INTERFACE.md` | 四份契约：逻辑模型、事务模型、持久性与失败、布局。 |
| `docs/8_DETAIL.md` | 引擎内部：键空间、提交、tile、压缩、manifest、恢复。 |
| `docs/9_IMPLEMENTATION.md` | 负载与 harness、构建顺序、主张→产物的证据，以及未决项清单。 |
| `docs/0_ROADMAP.md` | 里程碑、门、带负责人与验收标准的工作包，以及生效中的决定。 |
| `docs/0_STAGING.md` | 事实从到达到归档之间的位置；一旦有了归宿就不停留在这里。 |
| `docs/glossary.md` | 术语表，每条都指名拥有其含义的层文件。 |

`scripts/check-docs.py` 用一条命令判定三项常驻结构性质：层文件名、每个文件内的来源分区（source-tier）、每条 `docs/` 引用是否可解析。它的第四项检查——文档库在迁移中没有丢行——是 2026 年文档迁移自身的一次性验收，需用 `--only preserved` 对迁移前的提交跑一次；裸跑会跳过它（`scripts/check-docs.py:226`，`todo = [args.only] if args.only else [c for c in checks if c != "preserved"]`）。

参考目标：一块 NVMe，数据:内存 ≥20:1，在受 cgroup 限制的实验里（例如 200 GB / 8 GB）。

## 路线图

**已实现** —— 引擎本身，以及目前用来裁决论点的一切：

- 日志结构底座：能处理撕裂尾部的 WAL、A/B manifest、`FDBTILE3` tile 与按块原子提交；组提交每组一次 `fdatasync`。
- 学习轴：每区域可调的策略面（页大小、合并阈值、派生索引开关）按窗口重载，以及从 memtable+tile 合并视图构建、持久 base + 内存 delta 的 `order_no` 索引。
- 预研级的内部学习器结果：T1（吞吐）与 T3（漂移恢复）成立，T2（重组成本）成立，T4（写尖峰恢复）**不**成立。
- 外部基线记分板已测且输了；差距按工单归因到具体缺陷，修复按每请求工作量测量而非论证。
- 负载测试台（带字节冻结夹具的确定性生成器、开环定速器、KPI 仪器、计分）、按层归档的文档库，以及作为其常设检查的 `scripts/check-docs.py`。

**计划中** —— 按依赖顺序，来自 `docs/0_ROADMAP.md`：

- **M5 —— 公平的三臂重跑。** 论点里唯一需要安静机器的部分：在同一冻结轨迹上对着 sqlite 与 postgres 打 200 rps，所有效率仪器接上。它是"被挂起"而不是"空转"：仪器、重建链条，以及拒绝超过触发条件的臂的 loadavg 门都已写好（`.scratch/89-m3b-paired-200/`）；postgres 腿现在从一个受检查的容器里跑，并回报它测到的版本；在任何一对落地之前不允许声明吞吐数字。
- **M6 —— 预注册的 10 种子裁决与发布。** 在 ≥10x 实例上以 10 个独立种子跑 T1-T4，阈值完全按预注册，独立复核后，无论结果如何都发表。
- 其间可以在负载下完成的无机器工作：约 573 ms 屏障组没有替代品的按组阶段计时器，以及 WAL 预分配的结论（代码部分已写完并单元测试，计时未测）。
- 明确**不做**：通用 L2 共置（co-location）、多节点运行，以及比已提交块图更宽的查询语言——每一条都是 `docs/0_ROADMAP.md` 里的决定，而不是待办事项。

接下来往哪走：有意思的不是"学出来的布局能够被造出来"，而是它能否在别人也买得到的硬件上被证明更优。仓库的摆法让一个否定答案也可以发表——这次失败已经被记录、被归因、也被部分修复——而剩下的那个数字，等机器安静下来，是从记录里读出来的，不是被断言的。

## 参与贡献

见 [CONTRIBUTING.md](CONTRIBUTING.md)：范围、必须通过的检查，以及一个 pull request 应当带上什么。问题请开在 <https://github.com/ZisIsNotZis/flashdb/issues>。

## 许可

GNU Affero General Public License v3 —— 见 [LICENSE.md](LICENSE.md)。
