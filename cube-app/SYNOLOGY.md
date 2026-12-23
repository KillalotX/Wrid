# Wrid on Synology

This first deployment runs the browser timer and SQLite on the NAS. Bluetooth and automatic smart solves continue to run in the Windows app. The NAS starts with its own empty database. [Synology Container Manager](https://www.synology.com/en-global/dsm/packages/ContainerManager)

## Deploy the first container

1. In DSM, check that **Container Manager** is available for your NAS. Install it from Package Center if needed.
2. Copy the contents of `cube-app` to a folder on the NAS, such as `docker/wrid`, or extract the source bundle into that folder. Put `compose.yaml` and `Dockerfile` at the top level, and skip the local `data` and `target` directories. The app builds from this folder, and GitHub credentials are unnecessary for a copied source tree.
3. In **Container Manager → Project**, create a project named `wrid`, select that folder, and use its `compose.yaml`. Leave the Web Station portal disabled. Build and start the project. Compose tags the resulting image `wrid:0.2.0-beta`. [Synology Project setup](https://kb.synology.com/en-global/DSM/help/ContainerManager/docker_project)
4. Confirm the container is healthy. It listens on the NAS at `127.0.0.1:13000` using the host network. The `wrid-data` Docker volume persists SQLite outside the container. [Docker host networking](https://docs.docker.com/engine/network/drivers/host/), [Docker volumes](https://docs.docker.com/engine/storage/volumes/)

## Open the test instance

From Windows, forward the port over an existing DSM SSH connection on your LAN or WireGuard network. Keep the SSH terminal open while using the app.

```powershell
ssh -N -L 127.0.0.1:13000:127.0.0.1:13000 YOUR-DSM-USER@YOUR-NAS
```

Open [the NAS test timer](http://127.0.0.1:13000). Verify [the health endpoint](http://127.0.0.1:13000/api/v1/health), save a manual solve, restart the project, and confirm the solve is still in **Recent solves**. Keep the `wrid-data` volume across rebuilds. Browser access by NAS hostname is a later step that needs an access-control and HTTPS decision.

The existing GitHub repository is enough for the first build. A GitHub Actions workflow and a container registry can be added later to publish versioned images. Moving Windows solve history and syncing new smart solves are separate steps. The first deployment should be verified before moving any existing SQLite data.
