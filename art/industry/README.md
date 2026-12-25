# 化工设备 Blender 模型

本项目原创模型，沿用仓库 MIT 许可；无第三方模型、纹理或外部下载依赖。使用 Blender **5.2.3 LTS** 制作。

- `chemical_equipment.blend`：可编辑源文件。`Chemical Equipment Library` 场景保存 15 个命名组件；`Equipment Overview` 场景是共享组件网格的展示排布，不是游戏世界布局。
- `../../assets/industry/chemical_equipment.glb`：游戏使用的 glTF 2.0 二进制资源，含网格和 PBR 材质，由 `native-renderer` 编译时嵌入，无需安装 Blender。

覆盖常压罐、密闭罐、直管/两口弯管、泵、阀、双流换热器、单管架、三口蒸馏塔、五口回流蒸馏塔、冷凝器、再沸器和三通。设备的机械细节与仪表刻面仅用于外观，不代表新增过程功能或实时仪表读数。

## 编辑与导出

1. 在 Blender 打开源文件，切换到 `Chemical Equipment Library` 场景。保留组件名称、原点、材质和单位；不要导出展示场景或默认启动场景。
2. 修改后全选该库场景的网格，导出 glTF 2.0，格式选择 **GLB**，启用 **Selected Objects / Active Scene / Apply Modifiers / +Y Up**，导出到上述游戏资源路径。必须限定当前场景，避免其他场景的选中物体混入。模型已三角化；硬边已拆分，圆柱侧面和封头保留平滑法线。不要导出相机、灯光或动画。
3. 导出完成后运行 `just check` 和 `just test` 验证部件契约与渲染回归，并更新下面的 SHA-256。

源文件使用 Blender Z 向上；下表坐标均指导出后的 Y 向上坐标，1 单位 = 1 米。固定设备组件位于其占用格的局部坐标；缩放组件原点在底面轴心，接口组件原点在接口中心。

| 组件 | 坐标约定与用途 |
| --- | --- |
| `open_shell` | 半径 1、高度 1，底部封闭、顶部开口；缩放成罐/塔筒体 |
| `dished_head` | 半径 1、高度 1 的碟形封头，向 +Y 凸起 |
| `shell_band` | 外半径 1、高度 1 的加强环 |
| `plinth` | 半径 1、高度 1 的底座/密闭罐顶部人孔 |
| `ladder_metre` | 1 米梯段，朝 −Z，梯宽 0.365 米；沿高度重复 |
| `gauge` | 朝 −Z 的静态表盘；不显示模拟读数 |
| `pipe_shaft` | 从原点沿 +X 长 1 米，半径 0.087 米 |
| `port_flange` | 从原点沿 +X 伸入设备，外半径 0.12 米，8 个六角螺栓 |
| `pipe_joint` | 原点处半径 0.108 米的紧凑接头 |
| `pump` / `valve` | 1 格设备，中心 `(0.5,0.5,0.5)`，主管沿 X；整体旋转支持三轴 |
| `pipe_rack` | 单格支架，顶面低于 Y=0.375；仅按现有 X/Z 姿态旋转 |
| `heat_exchanger` | 2×1×3 格板式换热器主体，橙/蓝两条独立流道 |
| `condenser` / `reboiler` | 3×2×3 格卧式壳体、端盖、鞍座和内部连接外观 |

法兰和外部短管按 Rust 返回的端口放置。当前[原生装配](../../crates/native-renderer/README.md#工业设备装配)与权威服共用设备几何。可变罐径/塔高仅缩放壳体、封头和环，法兰、螺栓、梯段保持独立尺寸。梯子/表盘收在已有碰撞包络内，因此没有新增可攀爬规则。开口罐内部仍保留原来的实心碰撞与单液模型。

## 验证

现行验证使用[工业部件原件检查](../../crates/native-renderer/README.md#工业部件原件)、[工业离屏绘制](../../crates/native-renderer/README.md#工业离屏绘制)和[原生工业实窗验收](../../docs/r10/native-industry.md)。

| 文件 | SHA-256 |
| --- | --- |
| `chemical_equipment.blend` | `656ebc2afa0231cbcd93834f81bd0b254fbc0878294077062b47491f61ae78f3` |
| `chemical_equipment.glb` | `5396ff5edcc4098850836a29f40c2da1085c0321c8c37a47c06874444a1b140c` |

## 材质校准（写实第一阶段）

参考 Blender Principled BSDF 的金属/绝缘体与涂层分层。下列是有限实时材质的制作参数，并非实测材料数据库；没有新增内部物料、仪表功能或碰撞几何。

| 源材质 | 金属度 | 粗糙度 | Coat Weight / Roughness |
| --- | --- | --- | --- |
| Brushed stainless | 1 | 0.34 | 0 / 0.25 |
| Safety brass | 1 | 0.30 | 0 / 0.25 |
| Cool process / Warm process / Marine enamel | 0 | 0.38 | 0.28 / 0.24 |
| Cast graphite（哑光深色表面） | 0 | 0.56 | 0 / 0.25 |
| Gauge porcelain | 0 | 0.26 | 0.18 / 0.20 |

绝缘体 IOR 为 1.5；不锈钢目前没有真实拉丝微划痕/各向异性贴图。Blender 源颜色保持线性值，glTF 导入负责转换；运行时端口色环使用 `linear_to_srgb()` 与导入颜色保持一致。

Blender 参考球仅用于观察材质响应，最终效果以实际游戏窗口为准。
