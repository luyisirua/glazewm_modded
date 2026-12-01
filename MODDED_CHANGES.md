# GlazeWM Modded — 3 列层叠布局定制说明

本项目基于 GlazeWM 定制，新增 **横向最多 3 列 × 每列最多 3 层层叠布局**、**层叠阴影与 `+N` 溢出角标**、**固定大小窗口半格智能配对** 以及 **独立水平/垂直间距配置** 和 **托盘菜单汉化**。

## 核心特性

1. **横向最多 3 列（正常情况纵向不分屏）**
   - 1~3 个窗口横向均分 1~3 列。
   - 第 4 个窗口开始按列轮询叠放到已有窗口后面（第 4 个到第 1 列，第 5 个到第 2 列，第 6 个到第 3 列，以此类推）。
2. **露边层叠 + 阴影效果 + 最多 3 层（9 窗口）**
   - 后台层叠窗口向右上方（`top_right`）或左上方（`top_left`）露出边缘，点击露出的边缘即可将该窗口提到最前面。
   - 每列最多显示 3 层，3 列共最多同时显示 9 个窗口。
   - 层叠窗口自动附带柔和的边缘投影阴影，层次分明。
3. **超过 9 个窗口的 `+N` 溢出角标**
   - 当某列超过 3 层时（如第 10 个窗口落入第 1 列），超出层自动隐藏，并在该列前景窗口左上角显示 `+1`（第 13 个为 `+2`，以此类推）。
4. **固定大小 / 不可调整大小窗口智能分配**
   - 尺寸小于 1/3 列位置一半的固定大小窗口：占据 1/3 列的上半格，再出现同类小窗口时自动配对占据下半格（凑满一个 1/3 列）。
   - 大于 1/3 列一半的固定大小窗口：占据完整 1/3 列并居中显示。
5. **独立间距配置**
   - `gaps.horizontal_gap`：窗口左右相互间距。
   - `gaps.vertical_gap`：上下半格窗口间距。
   - `gaps.outer_gap.top` / `bottom`：屏幕上下外边距。

## `config.yaml` 配置示例

```yaml
gaps:
  scale_with_dpi: true
  inner_gap: '20px'
  horizontal_gap: '20px'   # 窗口左右相互间距
  vertical_gap: '20px'     # 窗口上下间距
  outer_gap:
    top: '60px'
    right: '20px'
    bottom: '20px'
    left: '20px'

layout:
  enabled: true                  # 启用 3 列层叠布局
  max_columns: 3                 # 横向最大列数
  max_stack_layers: 3            # 每列最大可见层数
  stack_direction: 'top_right'   # 层叠露边方向: 'top_right' 或 'top_left'
  stack_offset_x: 18             # 每层水平偏移 (px)
  stack_offset_y: 18             # 每层垂直偏移 (px)
  stack_shadow_enabled: true     # 层叠阴影效果
  overflow_badge_enabled: true   # 超过 3 层左上角显示 +N 角标
  manage_fixed_size_windows: true # 固定大小窗口半格/整格智能分配
```
