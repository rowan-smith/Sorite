---
title: Docker
---

# Docker

Connect Sorite to the Docker engine on your computer. The Services window then shows its Compose projects, containers, images, volumes and networks, and follows what happens to them. You can start, stop and remove containers, read their logs, open a terminal in them, and start a Compose project from its file. Images, volumes and networks can only be looked at so far.

You need Docker 25 or later: the `docker` program and an engine, such as Docker Engine or Docker Desktop. Sorite uses the program that is installed and brings none of its own. For Compose projects it needs Docker Compose too, which comes with Docker Desktop and with the package `docker-compose-plugin`.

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
| **Compose projects** | Each project with how many of its containers run, then its services, then their containers. A project that only has a file in the open folder shows as **Not started** |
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

## Work with containers

What you may do depends on what you allowed the connection. To allow more, open the connection's own page and tick what Sorite may do: **Look**, **Change** (start, stop, pause), **Remove** or **Run code** (terminals, and starting containers with unusual rights).

Select a container, then use the buttons above the tree or its context menu. Several selected containers are done together. Only what fits their state is offered.

| Action | What it does |
|---|---|
| **Start**, **Restart** | Starts it. One that ends at once is reported with its exit code |
| **Stop** | Asks its programs to end. Docker ends them by force after 10 seconds, or the time the container sets, and Sorite tells you when that happened |
| **Pause**, **Resume** | Halts its programs where they are, and lets them go on |
| **Kill** | Ends its programs at once. Asks first |
| **Remove**, **Stop and Remove** | Deletes the container and what was written inside it. Volumes and the image stay. Asks every time |

![The question before a container is removed. It names shop-migrate-1, says that this removes things for good and that volumes and the image stay. Cancel has the focus.](/img/docs/guides/services/remove-dark.png)

Sorite reads from the engine what an action achieved, and reports that. When you stop waiting, or the engine stops answering, it says that the outcome is unknown and reads the state again.

**Some containers can do more than others.** One may change folders of your computer, control Docker itself, use devices, run as an administrator or run with less protection than usual. Before Sorite starts such a container it tells you which rights it has and asks you.

### Read the details

**Details** shows how a container runs: its state, health check, command, ports, mounts, networks and labels. Unusual rights are listed under **Rights on this computer**.

![The details of shop-api-1: running, its image and times, a health check that failed 61 times in a row, its command, and its environment, whose values are hidden behind an eye.](/img/docs/guides/services/container-dark.png)

The value of every environment variable is hidden until you choose the eye beside it. So are commands, labels and messages that look as if they hold a password or a token. Sorite recognises these by their words, so a secret with an ordinary name can be shown.

### Follow the logs

Choose the **Logs** tab. It starts with the last 2,000 lines and goes on while it is open. What a container writes to its error output is red. You can stop scrolling, pause, hide the times, search, and copy everything. The pin keeps it reading while you look at something else.

![The Logs tab of shop-api-1 with times. A line about a failed request is red.](/img/docs/guides/services/logs-dark.png)

Logs can hold secrets. Sorite hides those it recognises, such as private keys and tokens of well-known services, and cannot know the others.

### Open a terminal

Choose **Open Terminal** and agree. Sorite uses the first of `bash`, `sh` and `ash` that the container has. An image without a shell has no terminal.

![A terminal named shop-web-1 · Docker that lists the folders of the container.](/img/docs/guides/services/container-terminal-dark.png)

The terminal ends when you close it, when the container stops, or when you take the permission back.

## Work with a Compose project

Open a folder with a `compose.yaml` (or `docker-compose.yml`) and allow the folder to run programs. The project then appears under **Compose projects**, whether it runs or not. Sorite looks for these files in the folder and three levels below it.

![The project bookshop, not started. Its details name the file, its two services with their images and what each needs, and say that api can read a folder of the computer.](/img/docs/guides/services/compose-dark.png)

Docker Compose itself reads the file, so everything it understands works: variables, profiles, `include`, `extends`. Sorite shows what came out.

| Action | What it does |
|---|---|
| **Start as Described…** | Creates, starts or replaces containers until everything is as the file says |
| **Build Again and Start…** | The same, with the images built again first |
| **Scale…** | Runs as many containers of one service as you type |
| **Start**, **Stop**, **Restart** | For the containers that are there, in Compose's order. No file is needed |
| **Take Down…** | Deletes the containers and networks of the project. Volumes and images stay |

All of them work on a whole project. All but **Take Down…** also work on one of its services.

### Look at the plan first

Before anything starts, Sorite lets Compose work out what it would do and shows you the list.

![The question before bookshop is started. It would create two containers, a network and a volume. It says that api can read the folder prices of the computer. Cancel has the focus.](/img/docs/guides/services/compose-plan-dark.png)

- **You agree to exactly this.** If the file, a variable, an image or a container changes before you answer, nothing is done and you are asked to look again.
- **A container that would be replaced is named.** What was written inside it is lost, so this needs the permission **Remove**.
- **What a service can reach on your computer is said**: folders, devices, Docker's socket, unusual rights. A setting Sorite does not know is mentioned too.
- **Building an image and starting a project run code**, so both need the permission **Run code**.
- **An image you do not have** shows as **downloaded**. Working out the plan downloads, builds and runs nothing.

![The question before bookshop is taken down. Two containers and a network would be removed. Volumes and images stay.](/img/docs/guides/services/compose-down-dark.png)

If you stop it on its way, or the engine stops answering, Sorite says that the outcome is unknown and reads the state again. It never tries again by itself.

### Choose files and profiles

Select the project and choose **File Settings…**.

![The settings of a Compose file: other files, files with variables, profiles and the project name.](/img/docs/guides/services/compose-settings-dark.png)

| Setting | When it is empty |
|---|---|
| **Other files** | `compose.override.yaml` counts when it is there |
| **Files with variables** | `.env` counts when it is there |
| **Profiles** | Services with a profile are left out |
| **Project name** | Compose chooses it, from the file or the folder |

The files have to be inside the open folder. Your choice is kept in your own settings, never in the project.

### Scale a service

![Scale for the service api, with a field for the number of containers.](/img/docs/guides/services/compose-scale-dark.png)

Type how many containers there should be. The plan follows, as with every start.

### Follow all logs together

The **Logs** tab of a project or a service shows the lines of all its containers. Each line begins with the name of its container.

### What is different from the command line

- **Variables come from files only.** Variables of the terminal Sorite was started in do not count. When one is missing, the plan says so.
- **Settings of Compose in `.env` count only while the file is read.** One that deletes containers the file does not mention, for example, has no effect.
- **Containers the file does not mention stay** when you start the project. **Take Down…** lists every container it removes.
- **Files from the network are not included** (`include` with a Git or registry address).
- **A service with `provider` or `models` is not started**: Compose would run another program on your computer for it.
- **Private registries.** Sorite does not use your sign-in yet, so an image from one has to be there already.

## What Sorite does with your Docker settings

- **Nothing in `~/.docker` changes what Sorite reaches or runs.** Every command gets an empty settings folder and the address you allowed. Plugins, proxies, credential helpers and the current context of your own settings do not count, nor do `DOCKER_HOST` and similar variables. The one exception is a context you name: Sorite reads its address there.
- **You are asked again** when the connection leads to another address, for example because a context was changed or a link points elsewhere, and when a different engine answers at the same address.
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
| Files are not read | The folder may not run programs. Click **Restricted** in the status bar to allow it |

## Turn it off

Docker is a bundled extension. Turn it off in **Extensions**: its connections end, and Sorite runs no Docker program. Your containers and the engine are not touched.

## Limits

- The code is part of Sorite until extensions can bring their own. That is a way to deliver it, not a sandbox.
- Contexts are read from `~/.docker`. A `DOCKER_CONFIG` that points elsewhere is not followed.
- An engine is recognised by the id it keeps with its data. A copy of that data has the same id.
- Asking an engine for its id starts the plugins that are installed for all users, for their names. Plugins in your own folder are not started.
- On Windows Sorite does not check who owns a named pipe.
- Lines of a container's two outputs are put in order by their times. When one of them arrives much later, it stays where it arrived.
- After you close a terminal, a program you started in it can go on inside the container. That is how `docker exec` works; stop the container to be sure.
- Tried with Docker Engine 29.9.3 and Docker Compose 5.7.1 on Linux. Docker Desktop, macOS and Windows engines have not been tried.
