---
title: Docker
---

# Docker

Connect Sorite to the Docker engine on your computer. The Services window then shows its Compose projects, containers, images, volumes and networks, and follows what happens to them. You can start, stop and remove containers, read their logs, open a terminal in them, start a Compose project from its file, build images, and exchange them with a registry. While you look at a container or a project, you see what it uses.

You need Docker 25 or later: the `docker` program and an engine, such as Docker Engine or Docker Desktop. Sorite uses the program that is installed and brings none of its own. For Compose projects it needs Docker Compose too, and for building images Docker Buildx. Both come with Docker Desktop, and with the packages `docker-compose-plugin` and `docker-buildx-plugin`.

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
| **Dockerfiles** | Those of the open folder, with the name their image gets |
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

### See what it uses {#measurements}

Choose the **Measurements** tab of a running container, a Compose service or a whole project. Each chart covers about the last two minutes, with the value now and the range in words above it.

![The Measurements tab of the project shop: a table with the processor time and memory of api, db, migrate and web, and charts of the sums below it.](/img/docs/guides/services/measurements-dark.png)

| Chart | What it says |
|---|---|
| **Processor** | 100% is one processor core. A container that keeps two cores busy shows 200% |
| **Memory** | What the container uses now, as Docker counts it |
| **Network received so far**, **Network sent so far** | Totals since the container started |
| **Disk read so far**, **Disk written so far** | Totals since the container started |
| **Processes** | Processes and threads |

A service or a project shows the sum of its containers. When you open it in the tree, a table compares what is directly under it. The table can be scrolled sideways.

Docker is asked only while this tab is open. When you leave it or hide the window, the measuring ends and the charts are forgotten.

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
- **An image you do not have** shows as **downloaded**, with the registry it comes from. Working out the plan downloads, builds and runs nothing.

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
- **Private registries.** Sorite signs in with what you [saved for them](#registries). It does this for images that are not there yet, also for those that a `Dockerfile` of the project begins with. The plan names them.

## Build an image

Open a folder with a `Dockerfile` and allow the folder to run programs. It appears under **Dockerfiles**, and so do files named like `Dockerfile.dev`, `api.Dockerfile` and `Containerfile`.

1. Select it and choose **Build…**.
2. Read what it would do, then choose **Build**.

![The question before shop/Dockerfile is built. It names the image and the folder it is built from, says that some files are left out, and which image it begins with. Cancel has the focus.](/img/docs/guides/services/build-dark.png)

**A build runs what the Dockerfile says**, on the engine and with access to the network, so it needs the permission **Run code** and asks every time. The question names each image it begins with and the registry that comes from. If the Dockerfile changes before you answer, nothing is built. The other files of the folder are read when the build starts.

**Build output** shows each step and what it writes while it runs. It stays until you close the connection.

![The Build output tab: seven numbered steps with their times, and at the end the name of the image and how long it took.](/img/docs/guides/services/build-output-dark.png)

### Choose how it is built

Choose **File Settings…**. Your choice is kept in your own settings, never in the project.

![The settings of a Dockerfile: image name, folder, stage, platform, build arguments, and whether to look for newer base images.](/img/docs/guides/services/build-settings-dark.png)

| Setting | When it is empty |
|---|---|
| **Image name** | The name of the folder, and what the file is called besides `Dockerfile` |
| **Folder it uses** | The Dockerfile's own. Its files can be copied into the image, but for those in `.dockerignore` |
| **Stage** | The last one |
| **Platform** | The engine's own |
| **Build arguments** | None. Never put a password here: the image keeps them |

Secrets, SSH keys and other builders cannot be given to a build yet. Use a terminal for those.

### Write Dockerfiles and Compose files {#write}

Sorite checks both while you type, completes them, and goes from a name to its definition. It does not need Docker for that. See [Dockerfiles](../languages/supporting-files.md#dockerfiles) and [Compose files](../languages/supporting-files.md#compose).

### Use Docker's language server {#language-server}

Docker's own `docker-language-server` can add hints about images, such as newer versions, and support for Bake files. Sorite neither includes nor downloads it.

1. Install it from [its project page](https://github.com/docker/docker-language-server), so that it is on your `PATH`.
2. Open **Extensions**, choose **Dockerfiles and Compose files**, and press **Allow…** under **Optional Programs**.

:::warning It does more than read
For each Dockerfile you open it runs `docker buildx build --call=check`. That uses your own Docker settings and your current engine, not the one you chose in Sorite. If the file begins with a `# syntax=` line, Docker downloads the image named there and runs it. The server also asks registries and Docker Scout about images. Do not allow it in a folder whose Dockerfiles you do not trust.
:::

Sorite turns off the server's usage reports. Compose files stay with Sorite.

## Run your program with Docker {#run-configurations}

A [run configuration](./tasks.md#services) can start something in the engine. In **Run/Debug Configurations**, press **+**, choose **Service** and then **Docker**. There are three kinds:

| What it does | For example | When it ends |
|---|---|---|
| **A container** | A check with the tools of an image | The container is removed |
| **A Dockerfile, built first** | Your program as it will be shipped | The container and the image are removed |
| **A Compose project** | The database your program needs | The containers and networks it created are removed |

![A configuration that runs a check in a container: image, command with one argument on each line, the workspace folder that it can read, and the network none.](/img/docs/guides/services/run-container-dark.png)

### Read what it does first

Below the fields, **What Run starts** shows the exact command and everything that comes with it. Read it, then press **Agree**.

![The same configuration further down. The command, the image that is there, that the container can read the project folder, that it is removed when it ends, and the button Agree for Check the shop.](/img/docs/guides/services/run-container-preview-dark.png)

- **You agree once.** Sorite asks again when something else would run or the container could do more: another image name, another mount, another port, or any change of the Compose project. A change of a Dockerfile's own steps does not ask again, because you change those all day.
- **An agreement ends with Sorite.** Nothing is kept from one day to the next.
- **Ports are for this computer only.** `8080:80` cannot be reached from others. Write `0.0.0.0:8080:80` for that, and the question says so.
- **Passwords belong into Environment**, as secrets. Sorite hands them to Docker without writing them into the command. The engine keeps a container's variables while it exists, and everybody who may use the engine can read them.
- **Find problems.** Choose under **Problems in its output** how your tool writes them. Paths inside the container are turned into files of your folder.

### A database, then your program

![What a Compose project would do: the container orders-db-1 and the network orders_default are created, and removed when it ends. Volumes, images and what was there before stay.](/img/docs/guides/services/run-compose-preview-dark.png)

1. Add a configuration for the Compose project. Under **Services** name the ones you need; what they need starts with them.
2. Add one for your program.
3. Combine both in a **Compound**: your program after the database, and the database ready **once its service says it is well**. That is the health check of its container.

![The Run window with the output of the database. Shop with its database is running.](/img/docs/guides/services/run-compound-dark.png)

- **Stopping removes only what this run created.** A container that ran before runs on, in the same network. One that existed but was stopped is started, and then runs on too.
- **Volumes and images stay**, so your data is there next time.
- **Nothing is replaced.** When a container is there but its description changed, the run refuses and says so. Start it once in **Services**, where you see what would be lost.
- **When Sorite crashes or is closed** while something runs, it stays in Docker. The next time Sorite starts, it says what is still there. **Remove** deletes exactly that, **Keep** leaves it and does not ask again.
- **The database is asked to end** and gets the time its container allows, so it can finish what it is writing.

![A notification: Left in a service by earlier runs. It names the container and the network of the database, with the buttons Remove and Keep.](/img/docs/guides/services/run-left-dark.png)

:::tip[Files that belong to somebody else]

A container that can change your folder writes with the user inside it, often `root`. Set **User inside** to your own number, such as `1000:1000`.

:::

## Work with images

Select an image to see its names, how it starts, its variables and the layers it is made of. The values of variables are hidden until you choose the eye.

![The details of the image shop: size, names, platform, the command it starts and its variables, whose values are hidden.](/img/docs/guides/services/image-dark.png)

| Action | What it does |
|---|---|
| **Give Another Name…** | Adds a name, such as `ghcr.io/ana/shop:1.2`. When another image has that name, the question says so |
| **Push…** | Sends the image to the registry its name begins with |
| **Pull an Image…** | On the group **Images**: downloads the one you type |
| **Remove…** | Takes this name away. With its last name the image is deleted. One that a container uses stays |
| **Remove Unused…** | On the group **Images**: see [Remove what nothing uses](#remove-unused) |

A name without a registry, such as `postgres:18`, belongs to Docker Hub (`docker.io`).

![The question before an image is pushed. It goes to ghcr.io, replaces what has that name there, and you are signed in as ana. A note says that whoever may read there can read everything in it.](/img/docs/guides/services/push-dark.png)

If you stop a push or a pull, or the engine stops answering, Sorite says that the outcome is unknown. It never tries again by itself.

### Sign in to a registry {#registries}

Select the connection and choose **Sign In…** under **Registries**.

![The page of the connection. Under Registries it says that ana is signed in to ghcr.io, with buttons to change that and to sign out.](/img/docs/guides/services/registries-dark.png)

Type the registry, your user name and a password. If the registry offers access tokens, use one of those: it can be limited and taken back.

- **The password goes into the credential store of your system**, not into a file of Sorite. It is used only when an action you agreed to needs it, and never shown again.
- **Each question says who is signed in** at the registry it names.
- **To use your sign-in of the `docker` program instead**, tick **Use Docker's own sign-in** when you push or pull. Docker then reads its own settings and may start the program that keeps your passwords. Sorite sees neither.

## Work with volumes

A volume keeps data when its container is gone. Select one to see where it is and which containers use it, also those that do not run.

![The details of the volume shop_data: its driver, when it was created and where it is. The table Used by names shop-db-1, which is running, has it at /data and may read and change it.](/img/docs/guides/services/volume-dark.png)

| Action | What it does |
|---|---|
| **New Volume…** | On the group **Volumes**: makes an empty one |
| **Remove…** | Deletes the volume **and the data in it**. One that a container uses stays: remove the container first |

Two volumes are special, and the question says so:

- **One that only leads to a folder or a share** is removed. The files there stay.
- **One of another driver** is handled by a program of the engine that Sorite does not know. To create one you need the permission **Run code**.

## Work with networks

Containers in the same network find each other by their names. Select a network to see its addresses, the containers in it and whether it leads out to other computers.

![The details of the network warehouse: its addresses, that it leads out, and the container shop-api-1 in it with its address and its other name there, prices.](/img/docs/guides/services/network-dark.png)

| Action | What it does |
|---|---|
| **New Network…** | On the group **Networks**: makes one on this computer |
| **Connect a Container…** | Puts a container in it, also while it runs. You can give it another name there |
| **Disconnect a Container…** | Takes it out. Connections it has open there end |
| **Remove…** | Deletes the network. One that has a container, running or not, stays |

![The form for a new network, with its name, a box for a network with no way out, its addresses and labels.](/img/docs/guides/services/network-create-dark.png)

Before a container joins or leaves, the question names the containers it will reach, or lose.

![The question before shop-api-1 joins warehouse: no other container is in it, and shop-api-1 can reach other computers through it.](/img/docs/guides/services/network-connect-dark.png)

The networks `bridge`, `host` and `none` belong to Docker. Sorite shows them and changes nothing about them.

## Remove what nothing uses {#remove-unused}

Right-click the group **Images**, **Volumes** or **Networks** and choose **Remove Unused…**.

![The question before unused volumes are removed. It names bookshop_orders of the project bookshop, and old-prices, and says that both are deleted with everything in them. Cancel has the focus.](/img/docs/guides/services/volumes-unused-dark.png)

- **You see every name first, and only those are removed.** Something that came to be unused while you were reading stays.
- **What has a name stays**, unless you tick **Also those with a name**. Without it only images that lost their name go, and volumes Docker made by itself. For networks every unused one is named.
- **A volume of a Compose project you took down counts as unused.** The question says which project it belongs to: you may want its data again.
- At most 30 go at once. The question says how many are left.

## What Sorite does with your Docker settings

- **Nothing in `~/.docker` changes what Sorite reaches or runs.** Every command gets an empty settings folder and the address you allowed. Plugins, proxies, credential helpers and the current context of your own settings do not count, nor do `DOCKER_HOST` and similar variables. There are two exceptions: a context you name, whose address Sorite reads there, and a push or pull for which you tick **Use Docker's own sign-in**.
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
- While Docker signs in, it writes the password into a folder that only you can open. Sorite deletes the folder with the call.
- You type the name of a container to connect. There is no list to choose from yet.
- A new volume has no options and a new network is a `bridge`. Use the `docker` program for others.
- Network and disk are totals, not speeds. Docker rounds them, so a speed worked out from them would be wrong.
- At most 300 containers are measured at once. Sorite says so when a project has more.
- When Docker stops answering while you measure, open the tab again.
- A run configuration has no terminal: a program that asks questions cannot be answered. Open a terminal in the container instead.
- A run configuration cannot run a command in a container that is already there.
- When Sorite itself ends while something runs, it is not removed afterwards. Look for the label `dev.sorite.run`.
- Tried with Docker Engine 29.9.3, Docker Buildx 0.39.0 and Docker Compose 5.7.1 and 2.38.2 on Linux. Docker Desktop, macOS and Windows engines have not been tried.
