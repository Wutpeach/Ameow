## Context

见proposal.md中的本人反馈。旧9805定位与当前渲染/命中共用toolbar_origin；PR149新增的Entry和本帧视口门槛独立于定位。

## Decisions

- 恢复旧GAP12与向下8px轨道原点，得到28px圆的可见顶差14px、净距15px。共用原点的圆钮、名称、蒙版和焦点自动同步。
- 保留native桥接直接取Full右边；它与旧origin−GAP语义一致，无需撤销修正。
- 只改定位；Entry、parent-ready和Scalar保持源码实现不变。删除既有定位测试中已失效的齐顶/8px断言，保留原有hover绘制余量、磁吸/命中和末端不变量，不新增相反常量的镜像测试。

## Risks / Trade-offs

回退只覆盖定位；复用已认可的入场证据，少量静态原生/命中检查绑定本轮源和二进制。实际物理键鼠/系统覆盖不因坐标检查提升为通过。
