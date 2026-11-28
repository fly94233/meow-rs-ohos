import { connection } from '@kit.NetworkKit';

// 找一条物理出口网络：VPN 自身的网络永远不能当代理 socket 的出口，
// 否则出站连接会绕进自己的 TUN。
// 照 Paws 的 entry/src/main/ets/vpnability/UnderlyingNetwork.ets 原样抄：
// 先试默认网络，再扫全部网络，条件是 NOT_VPN + INTERNET。
export async function getPhysicalNetwork(): Promise<connection.NetHandle> {
  const preferred = await connection.getDefaultNet();
  const preferredCaps = await connection.getNetCapabilities(preferred);
  if (
    preferred.netId > 0 &&
    preferredCaps.networkCap?.includes(connection.NetCap.NET_CAPABILITY_NOT_VPN) &&
    preferredCaps.networkCap?.includes(connection.NetCap.NET_CAPABILITY_INTERNET)
  ) {
    return preferred;
  }
  const networks = await connection.getAllNets();
  for (const network of networks) {
    const caps = await connection.getNetCapabilities(network);
    if (
      network.netId > 0 &&
      caps.networkCap?.includes(connection.NetCap.NET_CAPABILITY_NOT_VPN) &&
      caps.networkCap?.includes(connection.NetCap.NET_CAPABILITY_INTERNET)
    ) {
      return network;
    }
  }
  throw new Error('no physical Internet network is available');
}
