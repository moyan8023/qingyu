# 部署与配置

[返回轻屿首页](../README.md)

只想先看看界面，可以用 [本机试用模式](../README.md#在电脑上试用)。下面的正式部署示例使用 Linux、Docker 主机网络和本地 USB 存储。所有地址、密码、证书和硬盘路径都由使用者自己提供或生成。

## 1. 先选需要的功能

| 使用方式 | 需要准备 |
| --- | --- |
| 手机上传、网页浏览、批量下载 | 面板所在设备的固定内网 IPv4 地址、一个独立面板密码、两个可写目录 |
| 电脑映射盘和手机共用文件 | 把同样的两个目录放在已有的 SMB 共享下 |
| 导入和运行脚本 | 使用自带 Python 和 Node.js 的运行镜像 |
| 采集路由器状态和联网设备 | 额外提供路由器的内网管理地址和后台密码 |

**面板地址**是运行轻屿的设备地址。**路由器管理地址**是轻屿向其读取数据的设备地址。轻屿装在 BE7000 上时，面板地址和 BE7000 的管理地址可以一样，两者使用不同端口。主路由的地址另外填写。

| 初始化选项 | 采集方式 | 后台密码 |
| --- | --- | --- |
| `0` | 关闭路由器采集 | 不需要 |
| `1` | 单台 AX1500 | 只填主路由密码 |
| `2` | 单台 BE7000 | 只填主路由密码 |
| `3` | AX1500 主路由 + BE7000 子节点 | 可共用密码，也可分别输入 |

原型使用选项 3。单台路由器的配置和界面已用测试数据验证，实际设备列表和流量字段取决于固件。采集使用小米路由器的本地管理接口，只填 IP，不带协议、路径和端口。当前适配的是通过 HTTP 访问的管理接口，请只在可信内网启用。程序登录前会检查硬件型号。密码错误被拒绝后，请更新配置并重启服务。

## 2. 在电脑上准备镜像

从仓库根目录执行。以下示例使用支持 Linux ARM64 构建的 Docker Buildx。请按宿主机架构调整 `--platform`。编译在电脑上完成，路由器只运行构建好的镜像。

```sh
docker buildx build --platform linux/arm64 --target setup --load -t qingyu-setup:local .
docker buildx build --platform linux/arm64 --target runtime --load -t qingyu:local .
docker save -o qingyu-images.tar qingyu-setup:local qingyu:local
```

如果 Docker 就在同一台 Linux 设备上，可以省略导出和导入。否则，将镜像包传到目标 Docker 主机再导入。镜像不包含初始化后的账号、路由器密码或硬盘数据。

```sh
docker load -i qingyu-images.tar
```

后续命令在目标 Docker 主机的管理终端执行。需要能够创建容器、挂载卷和进入交互式终端。只有路由器网页文件共享权限时，可以先在另一台常开的 Linux 设备上试用，避免更动路由器固件。

## 3. 创建私有配置

```sh
docker volume create qingyu-state
docker run --rm -it --network none \
  --mount type=volume,src=qingyu-state,dst=/state \
  qingyu-setup:local init --dir /state/private
```

初始化工具离线运行。按提示依次输入以下内容。

1. 轻屿所在设备的固定内网 IPv4 地址和允许访问的网络前缀长度。常见的子网掩码 `255.255.255.0` 对应 `24`。当前支持 16 到 30 位。
2. 为 `admin` 设置至少 10 个字符的独立面板密码，请勿复用路由器密码。
3. 按上表选采集方式。选 `0` 时不会询问路由器密码。选 `3` 时再输入子节点地址，只有明确输入 `y` 才会沿用主路由密码。
4. 保存终端显示的证书 SHA-256 指纹和面板访问地址，首次访问时用于核对。初始化要求空目录，再次运行不会覆盖现有数据。

**保管好 `qingyu-state` 卷。** 私有目录由 root 持有，权限为 `0700`。面板账号只保存加盐后的密码派生值。路由器登录需要原始密码，`routers.json` 会在本地以明文保存，终端输入时不回显。卷里还有 TLS 私钥、脚本和历史记录。不要把卷放到 SMB 访客目录，不要把这些文件作为排错附件上传。

## 4. 连接 USB 硬盘并启动

先确认硬盘已经挂载。准备两个不同的可写目录。可以使用同一块 SSD 上的两个文件夹，不需要重新分区。把下面两行示例路径换成宿主机实际路径，两者都必须已经存在。

```sh
PHOTO_DIR=/mnt/ssd/photos/Qingyu
MEDIA_DIR=/mnt/ssd/media/Qingyu

docker run -d --name qingyu --restart unless-stopped \
  --network host --memory 96m \
  --mount type=volume,src=qingyu-state,dst=/state \
  --mount "type=bind,src=$PHOTO_DIR,dst=/photos" \
  --mount "type=bind,src=$MEDIA_DIR,dst=/media" \
  qingyu:local
```

服务只监听上一步填写的 IPv4 地址，默认端口 `17331`。例如，若填写的是示例地址 `10.0.0.20`，访问 `https://10.0.0.20:17331/`。使用自签名证书，首次访问请核对指纹。面板校验 Host 和 Origin，按初始化时的地址访问。手机需要连到允许的网段。无需公网端口转发，也无需给面板挂载 Docker 控制套接字。

`96m` 是示例容器内存上限，实际能否限制取决于宿主机。可用内存偏低时会拒绝启动新脚本或刷新文件索引。建议先用小文件试传，再看资源页的系统可用内存及脚本运行情况。

## 5. 在 Windows 上使用映射盘

### 映射网络驱动器

电脑打开「此电脑」就能看到硬盘，之后可以像用本地盘一样复制粘贴。**已经能从映射盘打开 `Qingyu` 的用户可以直接跳到[验证文件互通](#验证文件互通)。**

1. **找到共享地址。** 电脑连上家里的 Wi-Fi 或有线网络，确认接硬盘的路由器已开启 SMB 文件共享。如果硬盘接在 Mesh 子节点上，请用提供文件共享的那台设备的地址。轻屿不会自动开启 SMB。
2. **查看共享名。** 按 `Win + E` 打开文件资源管理器，在顶部地址栏输入 `\\10.0.0.20` 并回车。把示例 IP 换成自己的共享服务器 IP，开头保留两个反斜杠，去掉网页地址中的 `https://` 和端口。记下显示的共享文件夹名称。
3. **添加盘符。** 右键左侧「此电脑」，选择「映射网络驱动器」。也可以选中「此电脑」，在顶部「…」菜单里找到该命令。选择空闲盘符，在「文件夹」中填完整共享路径。下表按第 4 节的目录举例。
4. **保存连接。** 勾选「登录时重新连接」，点「完成」。如果 Windows 询问凭据，请使用 SMB 文件共享账号和密码。轻屿的 `admin` 账号只用于网页登录。需要第二个盘符时，再做一次第 3、4 步。

| 盘符 | 「文件夹」栏填写示例 | 对应第 4 节的宿主机目录 | 映射后打开 |
| --- | --- | --- | --- |
| `Z:` | `\\10.0.0.20\Photos` | `/mnt/ssd/photos` | `Z:\Qingyu\共享` |
| `Y:` | `\\10.0.0.20\Media` | `/mnt/ssd/media` | `Y:\Qingyu\共享` |

`Photos` 和 `Media` 都是示例共享名。请按第 2 步实际看到的名称填写，保留名称中的空格、括号和后缀。为让路径和面板提示一致，上表映射到 **`Qingyu` 的上一级目录**。如果共享直接指向 `Qingyu`，映射后打开 `Z:\共享` 即可。

**只有一个共享也能用。** 假设 `\\10.0.0.20\USB` 对应整个 `/mnt/ssd`，把它映射为 `X:` 一次就够。沿用第 4 节的挂载路径，照片在 `X:\photos\Qingyu\共享`，视频和资料在 `X:\media\Qingyu\共享`。网页仍用 Z、Y 标识两类存储，Windows 盘符以实际选择为准。

如果能打开网页却打不开共享，先检查 SMB 是否已开启、共享名是否准确、账号是否有读写权限。遇到来宾登录受限，优先在共享端设置有密码的账号。参阅微软的 [Windows 网络共享与映射说明](https://support.microsoft.com/zh-cn/windows/experience/connectivity-networking/file-sharing-over-a-network-in-windows)和 [SMB 安全说明](https://learn.microsoft.com/zh-cn/windows-server/storage/file-server/smb-security-hardening)。

### 验证文件互通

首次登录轻屿后打开「文件备份」，等备份库初始化完成。面板会在两个挂载目录中建立「共享」文件夹。以下按 Z、Y 双盘符示例验证。

| 文件用途 | 容器内的目录 | 按上述映射在电脑上看到的目录 |
| --- | --- | --- |
| 共享照片 | `/photos/共享` | `Z:\Qingyu\共享` |
| 共享视频和资料 | `/media/共享` | `Y:\Qingyu\共享` |
| 本机专属 | `/photos/设备编号` 和 `/media/设备编号` | 在网页点「查看路径」核对 |

1. 电脑复制一张测试照片到任一「共享」目录，手机点「刷新映射盘」，确认可以预览并下载。
2. 手机上选择「家庭共享」，上传一个小文件。电脑打开对应的「共享」目录，进入按设备命名的子目录核对。
3. 换一个浏览器登录，检查「家庭共享」可见，原浏览器的「本机专属」不会出现在网页中。

初次打开备份库时建立索引，网页上传完成时追加索引。通过映射盘复制、移动或删除后，需要手动刷新。每个空间最多扫描 5 万项，深入 12 层子目录。超过数量上限会保留上次索引。会跳过空文件、符号链接和常见临时文件。大批量复制时请等写入完成再刷新。

## 更改路由器

在没有文件传输或脚本运行时停止面板，运行配置工具，再启动面板。修改路由器地址、密码、切换单机与 Mesh，或者选 `0` 停用采集，都使用这一组命令。

```sh
docker stop qingyu
docker run --rm -it --network none \
  --mount type=volume,src=qingyu-state,dst=/state \
  qingyu-setup:local routers --dir /state/private
docker start qingyu
```

`routers` 只改采集配置。更换监控模式会重置设备和趋势统计基线，既有文件和脚本保留。若变更的是轻屿服务自身的地址，或需要续签一年期自签名证书，把中间命令中的 `routers` 换成 `listen`。新证书的指纹会变化。更换访问地址后，浏览器可能分配新的设备编号。

## 运行和维护

- **脚本**。只导入可信的 UTF-8 单文件脚本，最大 256 KiB。新脚本默认禁用。启用后可以手动执行或设置北京时间五段 Cron，例如 `0 8 * * 1-5` 表示工作日早上八点。最多并行一个任务，单次最多 120 秒。解释器切换到 UID/GID 60510 运行，不提供完整的沙箱隔离。
- **上传**。单路分块写入，每块 2 MiB。服务端保留至少 256 MiB 可用空间。缩略图由浏览器按需生成，不能播放的格式可下载原件查看。
- **权限**。面板按浏览器 Cookie 区分专属目录。SMB 用户依旧可能有权限访问这些目录。管理员能执行代码，账号仅供可信人员使用。
- **备份**。分别备份私有数据卷和两个存储目录。升级时复用原来的卷和挂载，避免清理数据卷。更改配置前记录现有配置，保留本地副本。
- **Arcane**。默认部署不需要 Arcane。仓库中的 `standby/` 是可选的 Linux 辅助程序，用于单独的管理容器。未配置时不提供启停功能，主面板正常运行。
- **排查**。登录失败先区分面板密码与路由器密码。网页打不开时先用 `docker logs --tail 30 qingyu` 查看启动错误，再核对宿主机 IP、网段、端口和卷权限。分享日志前请自行遮挡设备信息。

## 开发验证

在有 Rust 和 Python 3 的电脑上执行。集成测试使用临时账号、独立目录和回环 HTTPS，不读取正式私钥。Linux 解释器执行检查需要 root、足够内存和指定的解释器路径。

```sh
python -m pip install cryptography
cargo test --locked
python -m unittest discover -s tests -v
cargo build --locked
python tests/smoke.py target/debug/qingyu
```

Windows 上将最后一个路径改为 `target/debug/qingyu.exe`。设置环境变量 `QY_EXTRA_TESTS=1` 可增加分页测试。Windows 交叉编译可在安装 `aarch64-unknown-linux-musl` 目标后使用 [build-arm64.ps1](../build-arm64.ps1)，通过 `-ClangDir` 指定包含 `clang.exe` 和 `llvm-ar.exe` 的目录。
