# M2 dispatch 实现（#375 的最后一块，实现蓝图）

状态：设计定稿，未实现。所有前置已验证（M0 spike / M1 seam / 单元测试 / native 接线，
见 #381 与 #404 分析）。

## 现状

- `metalfx_dispatch_refusal`（fidelityfx.rs）占位：refusal 返回 PARAMETER。
- `METALFX_CONTEXTS` 持有 `Box<UpscalerConfig>`（render/output 尺寸 + flags），
  create 路径（metalfx_create）已工作并有测试。
- M0 spike（victory-metal/src/metalfx.rs `temporal_scaler_smoke`）已验证
  `MTLFXTemporalScalerDescriptor` → `MTLFXTemporalScaler` 的合成纹理用法。
- 标题调用链（PE 分析确认）：标题 → `amd_fidelityfx_upscaler_xbox.dll`
  （自己导出 ffxCreateContext/ffxQuery/ffxConfigure/ffxDispatch/ffxDestroy，
  import `d3d12_xs.dll` + `xmem.dll`，不经过 loader dll）→ 我们 serve 的 4 个导出。
  upscaler dll 的加载点在崩溃区之后（所有 headless 运行它从未加载）——
  游戏级验证需要先解决 #404（见该 issue 的 lag 累积分析）。

## 设计

### 1. HLE 层（fidelityfx.rs）

`metalfx_dispatch_refusal` → `metalfx_dispatch`：
- 读 `DispatchUpscale`（fidelityfx_common.rs：command list + 7 个 Resource
  [colour, depth, motion vectors, exposure, reactive, transparency, output]
  + rest[jitter, mv scale, sizes, sharpening, frame time, pre-exposure, reset]）。
- 第一个 Resource 是 command list（console 对象）——先解析列表，把
  `Cmd::MetalFXUpscale` 记进去，其余 6 个纹理解析成 native 纹理随命令携带。
- Windows 的参照实现：`pc_dispatch`（同文件，`external::host_texture` +
  `external::record`）——macOS 的等价物是 native 后端。
- `rest` 里的 reset 标志：reset=1 时 scaler 重置历史。

### 2. list.rs：新 `Cmd::MetalFXUpscale`

```
MetalFXUpscale {
    context: usize,          // METALFX_CONTEXTS 的 handle（scaler 缓存键）
    textures: [MetalTexture; 7],
    sizes: ([u32; 2], [u32; 2]),
    reset: bool,
    jitter: [f32; 2],
}
```

解析 console 纹理对象走 Draw targets 相同的 resource 层路径（textures.rs）。
解析失败 → 记 warn 并丢命令，不毒化整帧。

### 3. gfx.rs：`Pass::MetalFX` + `encode_metalfx`

- submit_passes 把连续的 MetalFXUpscale 命令折叠成一个 `Pass::MetalFX`。
- 编码：per context 缓存 `MTLFXTemporalScaler`（key = context handle）：
  首次用 `MTLFXTemporalScalerDescriptor`（纹理取首个 dispatch，尺寸取 config，
  isAutoExposure 按有无 exposure 资源）；后续重设纹理属性 + reset + jitter；
  `scaler.encode(to: cb)` 编进当前 MTLCommandBuffer。
- 已知风险：TemporalScaler 要求 motion vector 格式（R16G16 float 或 R32 uint 打包）；
  reactive/transparency mask 不支持——多余资源忽略。

### 4. 测试

- 单元：dispatch 测试需 console 纹理对象——仿 native tests（addr_tests）构造。
- 端到端：合成纹理 dispatch → 输出读回（缩放断言），仿 M0 spike，但全链路。
- 游戏级：依赖 #404 存活窗口。

### 5. 顺序

1. Cmd 变体 + list 记录 + 解析（list.rs / fidelityfx.rs）
2. Pass 变体 + scaler 生命周期 + encode（gfx.rs / metalfx.rs）
3. 合成端到端测试
4. 游戏级验证（依赖 #404 存活窗口）

## 已确认的接入点（代码走读）

- 标题命令列表对象 → 记录结构：`glue::with_list(list_obj, |t, list| ...)`
  （glue.rs:260）——`list` 是 `MetalList = TitleList<Metal>`（native/title.rs:49）。
  `TitleList{ list: NativeList<Metal>, done: Vec<(NativeList, Vec<Wait>)> }`，
  `segments()` 切分（wait 切段）→ submit 逐段 encode。
- `NativeList`（native/list.rs:1492）记录 `Cmd<Metal>`；submit 端把 Cmd 折叠成
  `Pass::{Compute,Render,Blit,ClearColorRects}`（gfx.rs submit_passes）。
- ffxDispatch 的接入：hle 的 `metalfx_dispatch` 解析 `DispatchUpscale` 后调
  `glue::with_list(dispatch.list.cast(), |t, tl| tl.list.metalfx_upscale(...))`
  推 `Cmd::MetalFXUpscale`；submit 端把连续的折叠成 `Pass::MetalFX`，
  在 encode 处用 per-context 的 `MTLFXTemporalScaler.encode(to: cb)`。
- Cmd 变体的纹理携带：`Cmd::Draw` 已带解析后的 targets（B::Texture 层）——
  MetalFXUpscale 同样在记录时解析（resource 层路径），不用泛型逃生舱。
- scaler 生命周期：victory-metal/src/metalfx.rs 挂 `MTLFXTemporalScaler` 缓存
  （key = METALFX_CONTEXTS handle）；reset/jitter/纹理重赋值按 dispatch 参数。
