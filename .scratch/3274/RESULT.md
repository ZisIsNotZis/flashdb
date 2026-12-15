# 11.7（2026-12-01，#4565 第一段）两个平台都从 `git clone` 起步、走普通入口真重建

**这一段的判词只有两句，都是实测：**

1. **公开仓库今天跑不了这个入口。** `origin/master` 已被 force-update 到 `f7a7706`（2026-11-26，937 个
   跟踪路径、深度 1），它是一段**不同的历史**：里面没有 `scripts/package-verified.py`、没有
   `engine/src/bin/flashdb-db.rs`、`docs/7_INTERFACE.md` 是 36,215 B 的旧版，**过不了打包脚本自己的门**。
   `ls-remote` 原文（`.scratch/3274/ls-remote.txt`）只有一行可见 ref：
   ```
   f7a77061c2ed242769f08fb61cba5c277fd0e31a	HEAD
   f7a77061c2ed242769f08fb61cba5c277fd0e31a	refs/heads/master
   ```
   所以「从公开检出重建」今天**只能**从「证明所描述的那个提交」起步，而那个提交不在任何公开 ref 上。
2. **Linux 宿主不能独立打出这个包**——不是文档、不是资料，是交付脚本里有三个 Windows 假设，其中
   第三个在这里实测无解（路径形态）。Windows 宿主在真 win32 CPython 3.12.16 上**能**，且我跑了
   两轮独立 clone 证明它是可重复的。

下面每个数字都由 `.scratch/3274/collect.py` 从产物里读出、写进 `evidence.json`，没有手抄。

---

## 11.7.1 两个检出怎么来的

两边都是 `git clone`（**不是**导出/工作副本；上一片已证明 bundle 不可用：主仓 `.git/shallow` 13 commits、
`--all` 包缺祖先）：

| | A（证明所描述的提交） | B（陌生人今天拿到的） |
|---|---|---|
| 命令 | `git clone --no-hardlinks --depth=1 --branch codex/whole-intent-database <主仓> A` | `git clone --depth=1 ssh://git@github.com/ZisIsNotZis/flashdb.git B` |
| 落地 | `bb958204…`（父 = `d6d23be…`，即两份证明的 `head_commit`） | **`f7a7706…`**（`f7a7706`/`refs/heads/master`） |
| 跟踪路径 | 1,449（1,443 + 夹具 6） | 937 |
| `scripts/package-verified.py` | 有（`2e30cab6…`，17,695 B，与主仓工作树同一字节） | **无** |
| `engine/src/bin/flashdb-db.rs` | 有 | **无** |
| `docs/7_INTERFACE.md` | `f02aebd9…` / 82,113 B（`#4556` 定稿） | `c13f42e3…` / 36,215 B（旧版） |

**A 里的夹具提交是显式的**（`bb958204` 的 `--name-status` 原文，来自 `evidence.json`）：

```
.scratch/3229/build-target/release/flashdb-db.exe
.scratch/3229/build-target/release/flashdb-session.exe
docs/7_INTERFACE.md
lin.json
scripts/package-verified.py
target/x86_64-unknown-linux-musl/release/flashdb-db
target/x86_64-unknown-linux-musl/release/flashdb-session
win.json
```

这 8 个路径**全部是从未跟踪的文件搬进 clone 的**，clone 本身一个都带不来。其中两件还带着一条
更容易被忽略的事实：Linux 证明给它自己的二进制记的键是
`target/x86_64-unknown-linux-musl/release/flashdb-db{,session}`，而 `.gitignore:8:/target` 把它们排除，
`git add` 原文拒绝：

```
The following paths are ignored by one of your .gitignore files: target
```

⇒ **`target` 下的交付字节在任何 clone 里都不会出现，除非强制加入。** 我用 `-f` 加进去了，并在
`stage.py` 注释里写明原因。

## 11.7.2 Windows 宿主：同一个未改脚本、两次独立 clone，都绿

入口（未改 `scripts/package-verified.py`；`win-entry.py` 只补 PATH 与 `safe.directory`，不碰源码）：

```
python.exe win-entry.py <clone>/scripts/package-verified.py --windows-build <clone>/win.json --linux-proof <clone>/lin.json
```

| 运行 | clone | EXIT | 交付目录 | 文件 | 字节 |
|---|---|---|---|---|---|
| A | `bb958204` 第一次 clone | **0** | `flashdb-0.1.0-bb958204-1796061430383956400` | 23 | 31,894,267 |
| A2 | 同一提交第二次独立 clone | **0** | `flashdb-0.1.0-bb958204-1796061555220925700` | 23 | 31,894,270 |

两次总字节差 **3**，我查到根上了：差的不是内容，是 `delivery.json` 里 3 条绝对路径（`root` + 两个 archive
`path`）从 `run\A\…` 变成 `run\A2\…`，每处多 1 字节；文件名里的 `-<time_ns>` 两处都是 19 位、长度相同。
其余 22 件逐件比对的结论见 §11.7.3。

`delivery.json` 里 `windows_clean_path_smoke: true`；烟测读数是完整的 4 条事务形态
（`create` → `atomic` 种子 → `atomic` 订单 → `atomic` 取消，btree 与 legacy 各一轮）：
总价 **1095**、**3 行**（`A×2=250`、`B×3=720`、`A×1=125`），取消后 `products` 回到
`A 10 / B 20`。**这不是**索引要的「完整业务事务」——那是第二段，这里只是入口自带的四条断言。

## 11.7.3 逐件比对：16 同、3 随 run 变、0 无法解释

`compare.py` 的判据写死在代码里（`identical` / `differs-by-run` / `differs-by-input` / `unexplained`），
`unexplained` 一律报错、不静默放行。原文结果（`comparison.json`）：

**A vs A2（同宿主、同提交、两个独立 clone）** — 路径集合相等，**20 同 / 3 变**：

```
differs-by-run   delivery.json
differs-by-run   flashdb-linux-x86_64.zip
differs-by-run   flashdb-windows-x86_64.zip
```

**A vs 上一片的产物 `PUB`（同宿主、不同夹具提交 `965e3d8` → `bb958204`）** — 路径集合相等，
**16 同 / 5 随 run 变 / 2 随输入变**：

```
differs-by-run     delivery.json
differs-by-run     flashdb-linux-x86_64.zip
differs-by-run     flashdb-linux-x86_64/BUILD.json
differs-by-input   flashdb-linux-x86_64/README.txt
differs-by-run     flashdb-windows-x86_64.zip
differs-by-run     flashdb-windows-x86_64/BUILD.json
differs-by-input   flashdb-windows-x86_64/README.txt
```

- **逐字节相同的是真东西**：两个平台的可执行件（`flashdb-db` `10cc9bde…` / `db.exe` `2c641856…`、
  `session` `4a71735f…` / `9bc74eb5…`）、`INTERFACE.md`（两平台都 `0b63c6b5…`）、`LICENSE.md`、
  四个 `examples/*.json`。
- **随 run 变的是凭证**：`-<time_ns>` 目录名、zip 的 sha、以及 `BUILD.json`/`delivery.json` 里
  指向这些名字的 JSON——ZIP 不跨宿主/跨 run 可复现，这是既有边界，不是回归。
- **随输入变的是两行文字**：`README.txt` 与 `BUILD.json` 都带 `Source commit:`；
  原文是 `bb958204…` 对 `965e3d8e…`。

## 11.7.4 绑定读数（按平台查，不按数组位置）

`BUILD.json` 每个平台只含**自己**那两条绑定（我第一版按位置取，读到假的 `false`，已改）：

| 平台 | `binds_bytes_to_a_build` | `proof_source_commit` | `shipped_bytes_equal_proofed_bytes` |
|---|---|---|---|
| linux-x86_64（两支） | **`null`** | `null` | `true` |
| windows-x86_64（两支） | 有值（记录自述） | **`d6d23be0…`** | `true` |

**可独立复核的那一半我也核了**：`win.json` 的 `canonical_sources` 有 89 条，我逐条拿 `git cat-file d6d23be:<path>`
按证明自己的规则（`\r\n`→`\n`）重算，**89 条全中、0 条缺失/不匹配**。所以「这些字节来自 `d6d23be` 的编译」
在来源一侧有可验证据；缺的只是「编译器真的从这份源码编出了它」那个环（证明是自述），这正是
`binds_bytes_to_a_build` 措辞里的 `does_not_prove`。

同时 `source_commit` = `bb958204…`（夹具提交），`proof_source_commit` = `d6d23be…`（证明里的
`head_commit`）——**§11.6.7 说的那个歧义在 clone 里照样出现**，不只是脏工作树。它和 Linux 的
`null` 同族：工作树/夹具模式**不主张**字节来自哪次编译。

## 11.7.5 Linux 宿主：三次尝试，一处比一处深

同一个 clone、同一个未改脚本，Linux 侧（真 WSL2 kernel 6.18.58.1、`python3 3.14.10`）：

| 尝试 | 补了什么 | EXIT | 原文 |
|---|---|---|---|
| 普通入口 | 什么都不补 | 1 | `KeyError: 'SystemRoot'`（line 143） |
| 加 `SystemRoot` | 一个目录 | 1 | `AttributeError: module 'subprocess' has no attribute 'CREATE_NO_WINDOW'`（line 145） |
| 加宿主假设（`lin-entry.py`） | `CREATE_NO_WINDOW=0` | 1 | `CalledProcessError` … `.exe` `create` `returned non-zero exit status 1` |

脚本里那两行原文（`evidence.json: entry_point_assumptions`）：

```
143: env=dict(os.environ);env['PATH']=str(pathlib.Path(os.environ['SystemRoot'])/'System32')+';'+os.environ['SystemRoot']
145: result=subprocess.run([str(win/'flashdb-db.exe'),*map(str,arguments)],cwd=win,env=env,capture_output=True,check=True,timeout=60,creationflags=subprocess.CREATE_NO_WINDOW)
```

**第三个假设才是根因，前两个只是顺路。** 交付脚本调用的是 `.exe`，在这台 WSL2 上 `.exe` 真能跑
（`/proc/sys/fs/binfmt_misc/WSLInterop` = `enabled`，`interpreter /init`），所以失败不是「没有 Windows」。
是**参数形态**：脚本传的是 `pathlib` 拼出来的 Linux 绝对路径，Windows 进程读不懂。同一对命令、同一
台机器、同一个二进制：

```
Linux 形态绝对参数 : exit 1  flashdb-db: 系统找不到指定的路径。 (os error 3)
Windows 形态绝对参数: exit 0  {"backend":"btree","revision":1,"status":"created"}
```

⇒ **要让 Linux 宿主独立出这个包，脚本必须改成按平台走、并把参数翻译成宿主形态**。那是改交付脚本，
不在本段授权内；这也解释了为什么之前所有 Linux 侧证据都是「拿 Windows 打的包来跑」。

**相反的那一半是成立的，而且我实测了**：同一棵交付树里的
`flashdb-linux-x86_64/flashdb-db`（`10cc9bde…`，ELF static-pie）在真 WSL2 kernel 上直接跑，
`create` → 4 条冻结调用全部 `EXIT=0`，总价 **1095** / **3 行** / 取消后 `A 10 / B 20`（原文
`linux-packaged-smoke.out`）。也就是**Linux 侧「跑包」有真证据，「打包」没有**。

## 11.7.6 公开检出今天到底差什么（`origin` 侧）

`B` 的实测：937 跟踪路径、无打包脚本、无 `flashdb-db`、`docs/7_INTERFACE.md` 36,215 B。用
`.scratch/3264/pi-gate.py`（从交付脚本 AST 取函数，不手抄）判那一版文档：

```
origin-tip FAIL package-verified: docs/7_INTERFACE.md needs exactly one standalone
"## Historical design contracts" line, found 0; the whole 36215 bytes would ship as the public interface
```

⇒ 就算把脚本塞进公开树，**那版文档自己就过不了门**。为了让 `COMPLETION.md` 不写错，我把「可执行
入口」与「发布状态」分开表述：

- **能**：从 `d6d23be` 的 clone + 8 个显式夹具路径，Windows 宿主两轮独立复现（§11.7.2–11.7.3）。
- **不能**：陌生人 `git clone origin` 后直接跑——今天没有入口、没有文档门、没有证明与字节。
  三样里两样（脚本、文档）是「文件在仓库里、但不在任何发布的 ref 上」；第三样（证明 + 二进制）
  连 `target/` 都被忽略，需要强制加入。

`scripts/package-verified.py` 在本机历史里的落点（`evidence.json: script_history`）：
`36f96de`（分支 `review/flashdb-portable-package`）、`4bc082c`、`7e316a9`。
远端只有 `f7a7706`。**一个可执行入口存在却被发布到另一个分支**这件事，本身就该进 `COMPLETION.md`。

## 11.7.7 没有改动的边界

主仓：HEAD 仍 `d6d23be`、暂存文件仍 **31**、`scripts/package-verified.py` 仍 `2e30cab6…`/
17,695 B、`target/delivery` 仍 1 个目录（`evidence.json: primary_boundary`）。未 commit/push。
`binds_bytes_to_a_build` Linux 仍 `null`；ZIP 不跨宿主；四项未测（大小写不敏感、符号链接、
非 ASCII 文件名、Windows 长路径）。

## 11.7.8 比对器的对照（变异臂）

「0 个无法解释」这句话本身要有对照，否则它只能证明我的分类表**同意**自己的输入。我拿证据树的副本注入
一行（`INTERFACE.md` 末尾追加 60 字节），再跑同一个比对器：

```
{'identical': 22, 'unexplained': 1}   ['flashdb-linux-x86_64/INTERFACE.md']   CONTROL_EXIT=1
```

⇒ 一个**内容**差异不会被「随 run 变」或「随输入变」吞掉。头两次对照都没成立（第一次拷错了层级、第二次
替换的字节在文件里不存在、sha 没变），两次都当场发现并重做——`RESULT.md` 不把没生效的对照算作证据。

## 11.7.9 复现

克隆是 2.3 GB，跑完即删；留下的是 62 MB 的交付树、stdout 与原文。**下面这条从留下的东西出发，我重跑过
（`COMPARE_EXIT=0`、`COLLECT_EXIT=0`）**：

```bash
cd /mnt/d/vibe/flashdb
python3 .scratch/3274/compare.py      # 两两比对 + 判 origin 那版文档；exit 1 仅当有无法解释的差异
python3 .scratch/3274/collect.py      # 从留下的产物重生成 evidence.json
```

要重新造检出（2.3 GB，需要网络与 ~70 s）：

```bash
python3 .scratch/3274/stage.py        # A = 本地 d6d23be 的 clone + 8 个夹具路径；B = 真 origin clone
# Windows 宿主（真 win32 CPython 3.12.16），从 clone 里跑未改脚本：
/mnt/d/vibe/backseat/.cache/python/cpython-3.12.16-windows-x86_64-none/python.exe \
  .scratch/3274/win-entry.py 'D:\vibe\flashdb\.scratch\3274\run\A\scripts\package-verified.py' \
  --windows-build 'D:\vibe\flashdb\.scratch\3274\run\A\win.json' \
  --linux-proof   'D:\vibe\flashdb\.scratch\3274\run\A\lin.json'
# Linux 侧三次尝试（`run/linux-run*.out` 就是它们的原文）：
cd .scratch/3274/run/A && python3 scripts/package-verified.py --windows-build win.json --linux-proof lin.json
```

## 11.7.10 本段新增的可复核文件（都在 `.scratch/3274/`）

| 文件 | 是什么 |
|---|---|
| `stage.py` / `staged.json` | 两个 clone 怎么造的、夹具 8 条路径 |
| `compare.py` / `comparison.json` | 逐件比对（20/3、16/5/2、`unexplained_total: 0`） |
| `collect.py` / `evidence.json` | 全部读数（含原文尾巴与绑定表） |
| `win-entry.py`（`ae243093…`）/ `lin-entry.py` | 两台宿主的启动器；后者只补宿主假设，注明它**不是**独立性的证明 |
| `windows-run.out`、`windows-run-A2.out` | 两轮 EXIT=0 |
| `linux-run.out`、`linux-run-probe2.out`、`linux-run-adapted.out` | 三次 Linux 失败原文 |
| `linux-packaged-smoke.out` | ELF 在真 kernel 上的 1095/3 行/A10 B20 |
| `ls-remote.txt` | 今天 `origin` 可见 ref 原文 |
| `evidence/A`、`evidence/A2` | 两轮交付树原文（各 23 件，含两份 zip）；64 MB 的主体在这里 |
| `origin-tip/7_INTERFACE.md`、`origin-tip/gate.out` | `origin` 今天那版文档与门判词的原文 |
| `run/linux-run*.out` | Linux 三次失败的完整 stdout |

## 11.7.11 事实更正（诚实记账）

我在本段中途先后得出两个**错**结论，都当场用测量推翻了，记在这里是因为它们正是「不能凭推理下判词」的例子：

1. **「`target` 下的二进制不能进 clone」** —— 成立，但不是我最初说的「证明的键路径都不在版本控制里」：
   `.scratch/` 那两支也在未跟踪区，只是不被 ignore；只有 `target/` 那一支被 ignore。
2. **「Linux 上跑不了 `.exe`，所以 Linux 不可能打包」** —— 前半句错：WSL interop 真的执行了 PE32+。
   真正的阻断是参数路径形态（§11.7.5），不是「没有 Windows」。

（本段另有两次我自己造成的假读数：`| head` 吞掉了子进程退出码、`glob('..')` 解析不到上层目录。
两处都已改成直接取真实状态，未写进任何判词。）
