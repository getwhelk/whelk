# macOS run isolation

This page records the design of a macOS Work run. A Work session
sets `platform` to `macos` when its tools must run on macOS, for example to
build an Xcode project and capture a simulator screen.

This page records the decision and the reason.

## The three decisions

1. A macOS run executes its tools in the tart VM pool, not in an in-process
   Seatbelt sandbox. The VM boundary is the isolation. A Seatbelt profile is a
   weaker boundary for untrusted build code than a separate VM.
2. The agent loop stays on the host. Only tool execution tunnels into the VM.
   The host runs the loop, the egress envelope and the record. The VM
   runs one command at a time for each tool call.
3. The screenshot returns as the image tool-result part on the event stream,
   the same part every client already renders.

## How a tool call reaches the VM

- Each command-executing tool takes a sandbox through its `run` method. The
  tool does not read a default sandbox itself. This closes a
  confinement hole: without the injected sandbox, a macOS run could run
  untrusted code on the host.
- For a Linux run, the injected sandbox is the host sandbox (Seatbelt or
  Landlock). For a macOS run, it is a `VmSandbox` bound to the run's VM.
- `VmSandbox` turns a host `CommandSpec` into a guest command. It uses the
  program basename and the arguments, so the guest resolves the program on its
  own PATH. The golden image carries Xcode and the toolchains. The host
  allowlist, the seccomp filter and the host program paths do not apply in the
  VM.
- The screenshot tool is in the tool set only for a macOS run. Its capture runs
  in the VM, where the simulator runs.

## The VM lifecycle

- The run acquires one pool permit when it starts. Apple permits at most two
  macOS VMs on one Mac.
- The run clones the golden image, sets the CPU and memory, starts the VM
  host-only, and waits until the VM answers.
- The run holds the VM for its whole life, so every tool call reuses one VM.
- The run stops and deletes the VM and releases the permit when it ends, is
  cancelled, or fails.

## Guest egress confinement

The boundary has two parts: the network layer blocks any direct route out, and
the one path that remains goes through the run's egress proxy.

- The VM runs host-only (`--net-host`). tart gives the guest an address on a
  private subnet with no default route and no DNS. So the guest cannot reach any
  host but this Mac on that subnet. A process in the guest that opens a raw
  socket to the internet has no route, so it fails. This is the boundary, and it
  does not depend on the guest honoring anything.
- The run's egress proxy is the one path out. `VmRun` starts it on the host,
  bound to the host address on the private subnet, which is the first address of
  the guest's subnet. The proxy carries the run's allowlist. The proxy resolves
  and reaches an allowlisted host over this Mac's network, and refuses the rest.
- `VmSandbox` sets the proxy variables in the guest to that host address and
  port. A client such as curl or git then reaches an allowlisted host through
  the proxy. The guest needs no DNS, because the proxy resolves the target. A
  denied command, or a run with no allowlist, gets no proxy variable and no
  route, so its egress is denied.
- The clone grant and the MCP grant stay on the host. The MCP server runs on
  the host (decision 2).
- The `macos-egress-confinement` lane is the gate, and it is adversarial. It
  boots a confined run, allows one host at the proxy, and checks four facts: a
  direct connection that ignores the proxy is refused for the off-allowlist host
  and for the on-allowlist host, the proxy refuses the off-allowlist host, and
  the proxy allows the on-allowlist host. The two direct checks are the real
  test, because they stand in for untrusted code. The lane needs a tart golden
  image, so it runs on a Mac VM host where `WHELK_SERVER_MACOS_IMAGE` names the
  image. The lane passed on a `macos-sequoia-base` golden image.
