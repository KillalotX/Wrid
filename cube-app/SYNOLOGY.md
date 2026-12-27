# Wrid on Synology

This first deployment runs the browser timer and SQLite on the NAS. Bluetooth and automatic smart solves continue to run in the Windows app. The NAS starts with its own empty database. [Synology Container Manager](https://www.synology.com/en-global/dsm/packages/ContainerManager)

## Deploy the first container

1. In DSM, check that **Container Manager** is available for your NAS. Install it from Package Center if needed.
2. Copy the contents of `cube-app` to a folder on the NAS, such as `docker/wrid`, or extract the source bundle into that folder. Put `compose.yaml` and `Dockerfile` at the top level, and skip the local `data` and `target` directories. The app builds from this folder, and GitHub credentials are unnecessary for a copied source tree.
3. In **Container Manager → Project**, create a project named `wrid`, select that folder, and use its `compose.yaml`. Leave the Web Station portal disabled. Build and start the project. Compose tags the resulting image `wrid:0.3.0-beta`. [Synology Project setup](https://kb.synology.com/en-global/DSM/help/ContainerManager/docker_project)
4. Confirm the container is healthy. It uses host networking and listens on `127.0.0.1:13000` by default. The `wrid-data` Docker volume persists SQLite outside the container. [Docker host networking](https://docs.docker.com/engine/network/drivers/host/), [Docker volumes](https://docs.docker.com/engine/storage/volumes/)

## Use Wrid directly on the LAN or WireGuard

1. Use a fixed LAN IPv4 address for the NAS, for example `192.168.0.17`. In DSM **Control Panel → Security → Firewall**, allow TCP `13000` from your trusted LAN subnet and from the WireGuard client subnet if it is routed separately. Add a deny rule for other sources on this port below those allows, with the Wrid rules above broader permits. If your WireGuard gateway masquerades traffic, DSM sees the gateway's LAN IP. Leave TCP `13000` without a router port forward. Wrid's browser UI relies on this network access control. [Synology firewall rules](https://kb.synology.com/en-ca/DSM/tutorial/How_do_I_configure_firewall_in_DSM)
2. Update the deployed Wrid source. In the NAS project folder next to `compose.yaml`, add this line to the existing `.env` file and keep its sync token.

   ```dotenv
   WRID_BIND_IP=192.168.0.17
   ```

3. Rebuild and recreate the container in the same project folder. The `wrid-data` volume is reused.

   ```bash
   cd /volume1/docker/wrid
   sudo docker compose up -d --build
   sudo docker compose ps
   ```

4. Open `http://192.168.0.17:13000` on the LAN. For WireGuard, use the same address once the VPN routes traffic to the NAS. In a split-tunnel setup, the client peer's `AllowedIPs` can include `192.168.0.17/32` or your home LAN subnet. If you already reach the NAS via WireGuard, try the same URL with your existing configuration first. [WireGuard routing](https://www.wireguard.com/#cryptokey-routing)
5. To sync directly, set `WRID_SYNC_URL=http://192.168.0.17:13000/api/v1/sync/solves` in the Windows app's `cube-app/.env.local` and restart the app. Use HTTP only on your trusted LAN or over WireGuard. The NAS sync token is required. Wrid uses this connection to upload solves and their favorites and comments, and to exchange saved algorithms and trainer checkmarks.

## Open the loopback instance over SSH

With `WRID_BIND_IP` unset or set to `127.0.0.1`, use an existing DSM SSH connection to forward the port. Keep the SSH terminal open while using the app.

```powershell
ssh -N -L 127.0.0.1:13000:127.0.0.1:13000 YOUR-DSM-USER@YOUR-NAS
```

Open [the NAS test timer](http://127.0.0.1:13000). Verify [the health endpoint](http://127.0.0.1:13000/api/v1/health), save a manual solve, restart the project, and confirm the solve is still in **Recent solves**. Keep the `wrid-data` volume across rebuilds.

The existing GitHub repository is enough for the first build. A GitHub Actions workflow and a container registry can be added later to publish versioned images. Moving Windows solve history and syncing new smart solves are separate steps. The first deployment should be verified before moving any existing SQLite data.
