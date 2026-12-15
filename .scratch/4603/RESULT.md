# 11.8（2026-12-01，#4607 第二段）一条完整业务事务，两台宿主各自的二进制

**本段只主张两句话，都是实测：**

1. **同一份脚本文件，在两台宿主上把同一条业务事务跑完了，可观测输出 84 行逐行相同**
   （`comparison.json`：`identical true`、`difference_count 0`、`length_gap 0`、
   两侧 `UNMET_TOTAL 0`）。不同的只有两行表头：`HOST …` 与 `BIN …`。
2. **取消后删掉一行库存，重开验证变红并点名 `B`**（`skus expected ["A","B"]` 等三条），
   同一检查在未受损副本上保持沉默。**两台宿主各跑各的红臂，判词分开记**（§11.8.5）。

**不主张**：两个包等价。交付件本身逐字节不同（`flashdb-db` ≠ `flashdb-db.exe`，ZIP 不跨宿主已被
第一段签过），所以这里证明的是「同一业务语义在两台宿主上都被这台机器的二进制执行并验证了」，
不是「两个产物是同一个东西」。

## 11.8.1 先说清「一行输出」是谁说的

父级要求台账每行写清哪个二进制、哪份输入、哪个宿主。本段的做法是**让脚本自己打在每一行前面**：

| 位置 | 谁写的 |
|---|---|
| `HOST linux-x86_64` / `HOST windows-x86_64` | 调用者传的 `--label`，这是唯一允许不同的行 |
| `BIN flashdb-db` / `BIN flashdb-db.exe` | 打包树里那支可执行件的文件名 |
| 其余 84 行 | 该宿主上那个二进制真实 stdout 经脚本判定后的打印 |

字节级绑定（跑之前该做、实际是跑完才补的，见 §11.8.7）：

| 可执行件 | 磁盘 SHA-256 | `BUILD.json` 记的 | 相等 |
|---|---|---|---|
| `flashdb-linux-x86_64/flashdb-db` | `10cc9bde928365eb61acf8dadc076166fe01c3135b4ff530f52b2cca9ad28a15` | 同 | **true** |
| `flashdb-linux-x86_64/flashdb-session` | `4a71735f9b3bff98a41333e55fd0e2c2147e55c5e18544c6dffa07416308e638` | 同 | **true** |
| `flashdb-windows-x86_64/flashdb-db.exe` | `2c6418564af9c0e6ec055d6d4e9274b943ec77728d3ec1dc3040e669250d4bdf` | 同 | **true** |
| `flashdb-windows-x86_64/flashdb-session.exe` | `9bc74eb58708b95724b7d82faa6d867221c4713accf6567c9e15c6e855e4b87c` | 同 | **true** |

四个 `examples/*.json` 两平台逐字节相同，且与 **HEAD `d6d23be` 的 blob 按 CRLF 折叠后**一致
（`PREFLIGHT_ALL_EQUAL True`, 16 项）。这条必须折叠比较：工作树里 `server-priced-order.json`
有 228 个 CRLF，包里是 LF，直接比工作树会得出错误的「不一致」——我第一版就写出了那个假读数，
改成对 `git cat-file HEAD:` 折叠后才对。

## 11.8.2 事务的五步与每步的读数（两侧相同，取 Linux 原文）

```
STEP 1-create        backend "btree"  status "created"  revision 1
STEP 2-write         seed committed, 2 行；订单 committed，建 4 行、ref 互不相同
                     returned.order.total 1095，line_count 3，skus ["A","B","A"]，行合计 1095
STEP 2b-stock…       stock_after_order A: stock 7（10-2-1） B: stock 17（20-3）
STEP 3-cross-table   order.totals [1095]；line_rows 3；lines_sum_to_order_total 1095
                     line_totals_reprice_from_catalog true（qty × 目录价 == 存档行价）
                     products A7/B17（按 lines 上的 sku 反查目录）；order_rows [{O-1,1095}]
                     access_paths {order:unique, lines:scan, products:unique, orders:scan}
                     rows_examined/matched/returned {order:[1,1,1], lines:[3,3,3],
                                                     products:[2,2,2], orders:[1,1,1]}
                     page_had_no_continuation false
STEP 4-cancel        committed；returned.products A10/B20；order []；lines []
STEP 5-reopen        新进程：order_rows []、line_rows []、order_total_rows []、
                     skus ["A","B"]、products A10/B20、stock_sum 30
```

- **跨表**不是两次单表查询：`lines` 通过 `join` 依赖 `order` 块，`products` 通过 `join` 依赖
  `lines` 块（`needs` 声明依赖，引擎按拓扑序执行）。所以「读到 3 行」是从订单号出发、
  经行表、再到目录表走出来的，不是把三张表各自扫一遍。
- **`access_paths` 是读数不是装饰**：`order`/`products` 走唯一索引，`lines`/`orders` 走扫描，
  四个块的 `rows_examined == rows_matched == rows_returned` 说明没有多余的行进入判定。
- **取消**的读数来自订单程序自己的 `returning`，不是我另算的：库存回到 A10/B20，订单与行都空。
- **重开**是**另一个进程**（`read-page` 新起），不是写它的那个句柄；这是父级说的
  「重开后能读到」的最小成立形式。

## 11.8.3 一份脚本、两台宿主：怎么做到同一份文件

`.scratch/4603/business-txn.py` 在两台宿主机上**同一个 SHA-256**
（`0adce628af481d195f2d41a13feaec0f92ba97212e714bc127ba67e4ae72d42e`），差异只在调用参数：

```
# Linux（ELF，真 WSL2 kernel）
python3 .scratch/4603/business-txn.py \
  --bin .scratch/3274/evidence/A/flashdb-linux-x86_64/flashdb-db \
  --examples .scratch/3274/evidence/A/flashdb-linux-x86_64/examples \
  --work .tmp/s2/linux --label linux-x86_64

# Windows（真 win32 CPython 3.12.16，PE32+）
/mnt/d/vibe/backseat/.cache/python/cpython-3.12.16-windows-x86_64-none/python.exe \
  D:\vibe\flashdb\.scratch\4603\business-txn.py \
  --bin 'D:\vibe\flashdb\.scratch\3274\evidence\A\flashdb-windows-x86_64\flashdb-db.exe' \
  --examples 'D:\vibe\flashdb\.scratch\3274\evidence\A\flashdb-windows-x86_64\examples' \
  --work 'D:\vibe\flashdb\.tmp\s2\windows' --label windows-x86_64
```

脚本里所有传入子进程的路径都先 `.resolve()` 成绝对路径：第一段量到 Windows `.exe` 读不懂
Linux 形态绝对路径（`os error 3`），所以这一步不是可选的兼容，是该缺陷的绕行。

## 11.8.4 比对器与它的对照

`compare.py` 的判据写死在代码里：丢掉 `HOST `/`BIN ` 两行后逐行相等、两侧都以 `UNMET_TOTAL 0`
结尾，否则 exit 1。原文（`comparison.json`）：

```
identical true · difference_count 0 · length_gap 0
linux_unmet_total  "UNMET_TOTAL 0"
windows_unmet_total "UNMET_TOTAL 0"
script_sha256_in_transcript 0adce628…2d42e
```

**对照臂（真做成了的那一次）**：把 `windows-run.out` 里第一处 `  stock_sum 30` 换成 `99`，
判据立刻变成 `identical false`、`difference_count 1`、`differences [[43, '  stock_sum 30',
'  stock_sum 99']]`、`CONTROL_EXIT=1`；恢复后 `sha256` 回到
`1b9725d4…9d565`、`RESTORED_EXIT=0`。

**另一次没成立的对照，记在这里**：我先用 `sed -i 's/^  stock_sum 30$/  stock_sum 31/'` 做对照，
`CONTROL_EXIT=0`、`identical true`。原因是这两个转录是 **CRLF**（86 行 86 个 `\r\n`），
`$` 在 CRLF 行上不匹配，替换一次都没发生——**对照没生效，不能算证据**。这正是第一段
「两次对照无效、作废不计」的同一个坑换了个位置。

## 11.8.5 红臂：两台宿主各一次，判词分开

**父级要的那条（删除一行 → 重开必须红并点名）**：复制取消后的实例，用文档化 API
（`delete_one` on `Product where sku="B"`）删掉 B，再由**新进程**跑同一个重开检查：

```
red_arm.removal_status "committed"
red_arm.read_exit 0
    skus ["A"]                         ← 点名缺了 B
    UNMET skus expected ["A","B"]
    products [{A,125,10}]
    UNMET products expected [A10, B20]
    stock_sum 10
    UNMET stock_sum expected 30
red_arm.complained true
red_arm.names_removed_sku true
```

**对照（同一检查、未受损副本）**：`control.silent []`。⇒ 红不是复制失败造成的。

**另一条字节级红臂（我自己加的，不是父级要求的）**：不经 API，直接在 `data.redb` 副本里找到
存档文档 `{"price":240,"sku":"B","stock":20}`，把 `20` 改成 `21`。结果：

```
byte_arm.edited {file data.redb, size 126976, offset 118938, from "20", to "21"}
byte_arm.read_exit 0        byte_arm.stderr ""
    products [… {"sku":"B","stock":21}]
    stock_sum 31  →  UNMET（两次）
byte_arm.not_verified_as_intact true
```

⇒ **重开验证是靠文件的字节在判定，不是只靠 API 的账本**：改一个字节，验证就报了。
同时这条也量到一件该记的事：**引擎没有拒绝这页，也没报错，静默读出被改过的值**。
我只记录读数，不替它下「哪里该有校验和」的结论——那需要另一段审计，不在本段授权内。

## 11.8.6 脚本写对之前踩到的三件事（都影响判词怎么写）

1. **`create` 要求目录不存在**：传一个 `mktemp -d` 出来的已存在目录 → `File exists (os error 17)`，
   之后每个调用都跟着报 `WAL segment … is missing`。实例路径必须是尚不存在的子路径。
2. **原子的选择器是标量，不是读侧绑定对象**：`where: {"sku": {"value": "B"}}` 被拒
   （`selector value has an incompatible type`），正确写法是 `where: {"sku": "B"}`。
3. **种子行的 `_ref` 不是 1、2**，实测是 `[2, 3]`（`1` 被目录/模式占用）。所以我第一版
   `expected [1,2]` 是错期望，已改成只判「插了 2 行」；**不拿引擎的内部编号当业务断言**。

## 11.8.7 诚实记账：该在跑之前做的校验，我是跑完才做的

`preflight.py`（16 项全过）是在事务跑完之后补的。**如果它发现某支二进制的 SHA-256 与
`BUILD.json` 不符，前面两次运行就该作废而不是当证据。** 这次它全过，运行有效；但这个顺序
本身是本段的缺陷，下一段应当先跑 preflight 再跑事务。

同样记账的还有一次自我污染：给红臂加 `byte-arm` 目录时忘了把它列进清理列表，第二次运行死在
`FileExistsError`；以及一次编辑残留让字节臂**在同一副本上跑了两遍**、转录里出现两段
`byte_arm.unmet`——都已删掉重跑，`0adce628…` 是清理后的脚本，两侧转录各 86 行（84 行判定 +
2 行表头）是它跑出来的。

## 11.8.8 本段没动的边界

零新 clone（全部用 `.scratch/3274/evidence/A/` 与 `target/delivery/` 的现成产物）；
`scripts/package-verified.py` 仍 `2e30cab6848…`；`docs/7_INTERFACE.md` 仍 `f02aebd9…`；
HEAD 仍 `d6d23be0…`；暂存仍 **31**；未 commit / 未 push；`binds_bytes_to_a_build` Linux 仍 `null`；
ZIP 不跨宿主；四项未测（大小写不敏感、符号链接、非 ASCII 文件名、Windows 长路径）。

`.tmp/s2/` 的实例目录已删；留下的可复核文件都在 `.scratch/4603/`：

| 文件 | 是什么 |
|---|---|
| `business-txn.py` (`0adce628…`) | 两侧同一文件；八步，含两条红臂与一条对照 |
| `linux-run.out` (`9478d9f2…`) / `windows-run.out` (`1b9725d4…`) | 两台宿主 86 行转录原文 |
| `compare.py` / `comparison.json` | 判据与判词（`difference_count 0`） |
| `control.json` | 对照臂原文：注入一处 `stock_sum 99` 后 `identical false`、`difference_count 1` |
| `preflight.py` / `preflight.json` | 四支二进制 × `BUILD.json`、四个 examples × HEAD 折叠比对 |

复现：

```bash
cd /mnt/d/vibe/flashdb
python3 .scratch/4603/preflight.py            # 16 项全等才继续
python3 .scratch/4603/business-txn.py --bin .scratch/3274/evidence/A/flashdb-linux-x86_64/flashdb-db \
  --examples .scratch/3274/evidence/A/flashdb-linux-x86_64/examples --work .tmp/s2/linux --label linux-x86_64
python3 .scratch/4603/compare.py              # 需要把两份转录先放成 linux-run.out / windows-run.out
```

## 11.8.9 浮上来给父级的那个决定（本段不开工）

第一段量到的事实（`origin/master` 无脚本、无 `flashdb-db`、旧版文档且过不了自己的门）加上本段：
**这四样东西（脚本、定稿文档、两份证明、四个被证明点名的二进制）今天只在本地历史与一个分支上。**
要不要把发布做出去，是一次真实的外部动作，不是我能单方面决定的。第三段（布局收益边界）仍排后。
