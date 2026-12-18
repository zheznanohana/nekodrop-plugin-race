# NekoDrop Race · 竞速

独立 Rust 商店插件，适用于 nekodrop 3.4.2 Preview 及以上版本。

1. 在插件商店安装「竞速」。打开侧栏的竞速页，登录 GitHub。
2. 选择保存位置，点击「生成竞速文件」。每个文件为 1,000,000,000 字节，新文件不会覆盖原来的样本。
3. 从已启用的传输协议中选一项。发送时回到主页点选使用该协议的设备；接收时，先把这份文件交给对端，再选择接收，由对端原样发回。
4. 每轮只计一次。结果保存在本机，可以另存 PNG，或选择上传到[竞速榜](https://nekodrop.studiozhe.com/race/)。每次公开调优配置都需要单独选择。
5. 在「我的成绩」可单独撤回配置、撤回成绩。有效期内的本机成绩可手动补交。

## 构建

Windows Rust stable，执行 'cargo test --locked --release'、'cargo build --locked --release'，再运行 'python package.py'。插件采用 NPP v3，宿主负责用户选择的文件、协议事件及 GPUI 界面。竞速插件运行在 AppContainer 中，保存本机记录，使用设备授权登录、一次性挑战和 P-256 签名提交单端核验成绩。
