# 2026-11-12 takeover: trustworthy evaluation, not a performance result

Goal/authority: docs/2_GOAL.md §0; current continuation state: docs/0_ROADMAP.md §Current host and continuation. Original external negative results remain valid under their original conditions.

## Observed evidence defect and correction

`score-pair.py` previously ignored `# INVALID` headers and merely displayed (rather than enforced) arm start load. It could also produce a verdict on fewer than the specified five pairs or a different offered rung. Running it on the historical invalid-2026-10-27 directory printed nine invalid arms and refused only because a final arm was missing: no false historical win was observed, but rejection was accidental rather than based on invalidity.

The scorer now fails closed (exit 3) for these inputs, before computing a verdict. The reducer and met/falsified inequality are unchanged. This gate validates necessary evidence conditions, not provenance completeness: it does not independently reconstruct the quiet minute, corpus digests or whole experiment identity; the run script/records retain those responsibilities. Independent worker review identified additional shell risks: partial reruns could mix old pairs, and nonzero driver exits were ignored. Production shell runs now require five pairs and a clean p*-* output namespace (existing files are preserved and refused, not overwritten); any failed driver invalidates the campaign before scoring. Smoke remains a separate unscored one-pair path.

Checks: `python -m unittest discover -s .scratch/92-takeover -p test_paired_scorer.py -v`: five tests passed. Cases cover historical INVALID marker, absent/malformed/nonfinite/negative/high start load, wrong rung, partial campaign, unchanged met/falsified decisions on synthetic five-pair rows. Synthetic rows test logic, not real engine performance.

Additional shell validation: three tests passed using installed Git Bash: syntax check; actual startup refusing partial/existing campaigns in an isolated copy while preserving prior files; and actual driver-exit guard executing with an exit-7 stub, marking invalid and exiting before scoring. These are gate tests, not Linux cgroup or engine-load validation. Combined scorer/shell suite: 8 passed.

## Execution environment

Current project is D:/vibe/flashdb. System Python reports 3.14.10; uv's environment is separate (worker observed 3.15.2). Rust, C compiler, Docker/Postgres/SQLite CLIs not found on PATH; no ~/.cargo/bin. WSL exists but no distribution; root separately confirmed disabled WSL/VirtualMachinePlatform features and owns shared restoration/reboot coordination. ssh.exe and ~/.ssh filenames exist; no remote host authorization inferred, no private key read and no connection attempted. No container/WSL services or DOCKER_HOST/SSH environment endpoint found in the targeted checks. No global install occurred.

Rust manifest/tile/WAL use Unix FileExt and telemetry uses /proc; original cap uses systemd scopes. A Windows source port would not preserve measurement semantics cheaply.

## Integrated harness acceptance

Manager reviewed worker changes in baseline_0b.py, cold_0b.py and test_baseline_0b.py:
missing raw counters retain additive provenance through normalization, and KPI totals/ratios
become null with reasons rather than favorable zeros. Idle explicit zeros remain valid.
The manager's independent final command was `uv run --frozen --with pytest python -m pytest -x -vv --basetemp ../.scratch/92-takeover/manager-pytest-tmp` from harness/:
221 passed, 1 skipped in 52.19s, exit 0, Python 3.15.2. Full log: manager-harness-final.log.
The skip is the real Linux ps process probe; no Rust/storage-load acceptance follows.
An earlier manager run was terminated after output showed one failure and slow progress, without a traceback; the failure's cause is unknown. Timing-sensitive pacer tests are a plausible exposure, not an established diagnosis. Both final isolated runs completed, but this does not erase the earlier observation.
Worker before/after regressions, normalization-path discovery, host-specific fixes and historical audit are in harness-report.md, harness-audit.py and harness-historical-audit.json. Existing normalized files cannot establish pre-normalization instrument completeness.

## Next genuine load recipe (after root supplies Linux)

1. Use Linux filesystem (not a Windows-mounted benchmark data directory); record CPU/storage/kernel, fsync floor, tool versions, free memory, active jobs and cgroup support. Build/test engine workspace and run full harness tests; never inherit October container/version facts.
2. Read `.scratch/89-m3b-paired-200/prepare-instance.sh` and its instance-record contract; regenerate trace and instance with current release binary, saving digests and exact build revision. The rebuilt instance must match across arms, not be claimed identical to October M1.
3. Run the existing `SNAP_RECORD=... bash .scratch/89-m3b-paired-200/paired-200.sh --wait-min 30` under root-coordinated CPU/IO quiet time, with five pairs and its enforced 128MiB scope. Refusal is not a throughput loss. Inspect complete output and phase breaches; current scorer regressions must pass first.
4. For M5 use the same frozen trace and logically identical seeded data for flashdb/sqlite/postgres, open-loop schedule, default SQLite WAL checkpointing, fsync/synchronous_commit on and competent PostgreSQL settings inside equal enforced cap. Save actual server version and settings. Begin with small setup/oracle/restore smoke to verify pipeline, explicitly not >=10x product evidence. Then rebuild the >=10x corpus and run three-arm paired blocks; record all ladder components and unknowns, not missing counters as zero.
5. Use existing M4 classifications before tuning any gap. A smoke comparison and a five-pair internal result cannot establish external superiority.

## Optional Linux instrument preflight input (09:58)

Root's QEMU TCG Python guest may support correctness-only checks, never the performance recipe.
One bounded input was proposed to root, not run locally: `linux_detector_probe.py` (generated by
`build_linux_detector_probe.py` from unchanged production function AST). It tests the exact ps
options the harness needs, a real marked child process positive, and self-process exclusion;
all children are reaped. Exit 3 means the guest ps instrument is unsupported, 1 a detection
failure with supported ps, 0 success. The generated file embeds the production source hash.
Root owns single-guest scheduling/injection; no shared resource files were changed here.
This is useful because BusyBox ps may lack the production option syntax and Windows skipped
this real-process test. It does not show that the guest is quiet or certify any engine KPI.

Owners: project manager accepted/integrated the completed harness worker package and owns continuation; root owns Linux host restoration and guest scheduling. No GPU needed or permitted under the current hard pause.
