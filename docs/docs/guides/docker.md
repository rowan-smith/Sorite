---
title: Docker
---

# Docker

Connect Sorite to the Docker engine on your computer. The Services window then shows its Compose projects, containers, images, volumes and networks, and follows what happens to them. For now it only looks: starting, stopping and removing come next.

You need Docker 25 or later: the `docker` program and an engine, such as Docker Engine or Docker Desktop. Sorite uses the program that is installed and brings none of its own.

## Add an engine

1. Open **Services** and choose **Add Service…**.
2. Choose how to reach it:

   | Choice | Use it for |
   |---|---|
   | **The engine on this computer** | Docker's usual address. For another one, such as a rootless engine, type its socket (`/run/user/1000/docker.sock`) or, on Windows, its pipe (`npipe:////./pipe/docker_engine`) |
   | **Docker Desktop** | Docker Desktop, when its engine is not at the usual address |
   | **A Docker context** | A name that `docker context ls` shows, if it leads to this computer |

3. Choose **Save**. Sorite shows where the connection leads and asks what it may do.

![The form for a new service. Docker, the engine on this computer, is chosen; the name is Docker and the address is empty. It says that nothing is contacted until you allow it.](/img/docs/guides/services/add-dark.png)

![The question whether Sorite may use Docker. It leads to unix:///run/docker.sock on this computer. Sorite may look. A note says that whoever can use the engine can change every file on the computer. Cancel has the focus.](/img/docs/guides/services/allow-dark.png)

Nothing is contacted before you choose **Allow**. You can take it back at any time on the connection's own page; whatever was running ends at once.

![The Services window connected to a Docker engine. The engine is selected, and its details list the version, API, system, kernel, address and parts.](/img/docs/guides/services/engine-dark.png)

## See what is there

Open a group to read it. Select a row to see its details beside the tree.

![The Services window with the Compose project shop open. Its service api is unhealthy. Below it is the group Containers, where shop-api-1 is selected; its details list the image, state, project and service.](/img/docs/guides/services/tree-dark.png)

| Group | What it shows |
|---|---|
| **Compose projects** | Each project with how many of its containers run, then its services, then their containers. A project without a container is not listed |
| **Containers** | All of them, also those that have ended, with their state, image and ports. A failed health check shows as **Unhealthy**, and an end with an error in red |
| **Images** | One row for each name, with its size. **not used** marks those no container uses |
| **Volumes** and **Networks** | Their name and driver |

**You do not have to refresh.** While the Services window is open, Sorite listens to the engine, so a container you start in a terminal appears by itself. When the engine stops, Sorite says so and connects again when it is back. With the window hidden for half a minute it stops listening, and reads again when you return.

A list is read 500 rows at a time. Choose **Read More** below them for the next. Sorite keeps up to 20,000 rows of one engine; the filter finds what is beyond them.

### Find something

Type in the filter, or choose a value beside it. Both look at everything the engine has, not only at the rows you see.

| To find | Do this |
|---|---|
| A name, image, id, project or service | Type a part of it |
| What has a label | Type `label:tier` or `label:tier=backend`. More than one has to match |
| Containers in a state, such as running or unhealthy | Choose it under **Containers** |
| Images, volumes and networks to clean up | Choose **Not used by a container** |

![The same window with the filter on Unhealthy. Only shop-api-1 is left, in its project and in Containers.](/img/docs/guides/services/filter-dark.png)

## What Sorite does with your Docker settings

- **Nothing in `~/.docker` changes what Sorite reaches or runs.** Every command gets an empty settings folder and the address you allowed. Plugins, proxies, credential helpers and the current context of your own settings do not count, nor do `DOCKER_HOST` and similar variables. The one exception is a context you name: Sorite reads its address there.
- **You are asked again** when the connection leads to another address, for example because a context was changed or a link points elsewhere.
- **A socket has to be yours or the system's.** One that belongs to another user, or lies in a folder where everybody can replace it, is refused.
- **Only this computer.** Addresses over the network (`tcp://`, `ssh://`) are refused for now.
- **AI cannot use it.** No tool or context gives an AI access to a service.

:::warning

Docker's socket gives the rights of an administrator: whoever can use it can read and change every file on the computer. This is so with every tool that uses Docker.

:::

## When it does not connect

| Sorite says | What to do |
|---|---|
| Nothing is at the address | Start Docker, or type the address your engine uses |
| You may not use this engine | On Linux, only administrators and the group `docker` may. [Docker explains the choice](https://docs.docker.com/engine/install/linux-postinstall/) and what it means for security |
| The engine or the program is too old | Update to Docker 25 or later |
| What answers there is not a Docker engine | Podman and other engines are not supported |
| It leads over the network | Use an engine on this computer |

## Turn it off

Docker is a bundled extension. Turn it off in **Extensions**: its connections end, and Sorite runs no Docker program. Your containers and the engine are not touched.

## Limits

- The code is part of Sorite until extensions can bring their own. That is a way to deliver it, not a sandbox.
- Contexts are read from `~/.docker`. A `DOCKER_CONFIG` that points elsewhere is not followed.
- If a different engine is started at the same address, Sorite does not notice.
- On Windows Sorite does not check who owns a named pipe.
- Tried with Docker Engine 29.9.3 on Linux. Docker Desktop, macOS and Windows engines have not been tried.
