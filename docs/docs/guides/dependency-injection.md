---
title: Dependency injection
description: See what a .NET, Spring, Angular or FastAPI project registers, how long it lives, who asks for it, and what is missing, ambiguous, held too long or in a cycle.
---

import ThemedImage from '@theme/ThemedImage';
import useBaseUrl from '@docusaurus/useBaseUrl';

# Dependency injection

The **Dependency Injection** window lists what a project registers and who asks for it. It works for .NET, Spring, Angular and FastAPI, each by its own rules. You can go from an interface to the class that answers it, and see mistakes before the program starts.

Sorite reads the source. Nothing is built or run, and no container is made.

<ThemedImage
  alt="The Dependency Injection window beside a C# file. Two problems stand first: Orders asks for IDiscounts, which nobody registers, and CachedPriceList is a singleton that holds something scoped. Below are the registrations by lifetime. Orders is open and shows where it is registered, what it asks for with the class that answers, and who asks for it."
  sources={{
    light: useBaseUrl('/img/docs/guides/dependency-injection/window-light.png'),
    dark: useBaseUrl('/img/docs/guides/dependency-injection/window-dark.png'),
  }}
/>

## Switch it on

It is off at first. Open **Extensions**, search for **Dependency Injection** and enable it.

## Open the window

1. Open a file of the project, for example `Program.cs`.
2. Run **Show Dependency Injection** from the command palette (**Ctrl+Shift+P**).

With several projects, choose one at the top of the window. Sorite reads the project once when you ask. If you change an open file afterwards, the window says so, and **Read the Project Again** brings it up to date.

## What the window shows

- **Problems** come first. They are also in the [Problems](./search-and-problems.md) window.
- **What is registered** is in groups by how long it lives, in the framework's own words: *Singleton*, *Scoped* and *Transient* in .NET, *singleton* and *prototype* in Spring.
- **Ask and are not registered** has controllers, endpoints, components and others that the framework makes itself.

Open an entry to see where it is registered, what it asks for with the class that answers, and who asks for it. Click a line to go there. Right-click for more.

**Filter** looks at types, services and keys. **Problems Only** keeps what has a problem.

## Ask from the editor

Put the caret on a name and run a command from the palette:

| Command | What it does |
|---|---|
| **Go to Registration** | Goes to the line that registers the type. On a constructor parameter it goes to the registration that this parameter gets, also with a key. With several it lists them. |
| **Show Who Asks for This** | Lists who asks for the type. |

If the project was not read yet, or an open file changed, Sorite reads it first.

## Draw it

**Show Diagram** draws who asks for whom. Right-click an entry for **Show What It Uses** or **Show What Uses It**. The diagram is that of [Architecture](./architecture.md), with its filters, cycles and export, and needs that extension to be on.

<ThemedImage
  alt="The diagram of the same project: OrdersController at the top asks for Orders, which asks for CachedPriceList, Repository and MailNotifier. Each box says its lifetime."
  sources={{
    light: useBaseUrl('/img/docs/guides/dependency-injection/diagram-light.png'),
    dark: useBaseUrl('/img/docs/guides/dependency-injection/diagram-dark.png'),
  }}
/>

## What counts as a problem {#problems}

Every framework has its own rules, and Sorite does not use those of one for another.

| | .NET | Spring | Angular | FastAPI |
|---|---|---|---|---|
| Nobody registers it | Yes | No: a library or auto-configuration may have it | Yes | No: a dependency is the function itself |
| Several answer | No: the last one wins | Yes, unless one is `@Primary` or has the name | No: the last one wins | No |
| A longer life holds a shorter one | Yes | No: Spring may put a proxy between them | No | No |
| They ask for each other | Yes | Yes | Yes | No |

Something is called missing only if it is declared in the project and nothing that Sorite cannot read may register it. A call such as `Scan` or `AddMediatR` with an assembly can register anything, and the window then says so instead of reporting a problem. A call that Sorite does not know and that names a type, such as `AddRefitClient<IRatesApi>()`, leaves only that type open.

## What is read

| Framework | Registrations | Who asks |
|---|---|---|
| .NET | `AddSingleton`, `AddScoped`, `AddTransient` with `TryAdd` and keyed forms, `typeof`, open generics, instances and factories; `AddHostedService`, `AddHttpClient<T>`, `AddDbContext` and its variants | Constructors of what is registered, controllers, hubs, middleware, pages and components; `[FromServices]` and `[FromKeyedServices]`; minimal API endpoints; `@inject` and `[Inject]` |
| Spring | `@Component` and its kind, `@Bean` methods, Spring Data repositories, with scope, name, `@Primary`, `@Profile` and `@Conditional…` | Constructors, fields and setters; `List`, `Optional` and `ObjectProvider`; `@Qualifier` |
| Angular | `@Injectable`, `providers` of the application, modules, routes and components, with `useClass`, `useExisting`, `useValue` and `useFactory` | Constructors and `inject(…)` |
| FastAPI | Functions and classes used with `Depends` and `Security` | Path operations and other dependencies |

## Limits

- **It is what the source says, not what the program does.** A condition is shown as it is written (`@Profile("dev")`) and not worked out. A registration inside an `if` counts as made.
- What a library registers is not seen. Names are matched by how they are written, without the compiler.
- Other .NET containers, such as Autofac, are not read.
- In Angular the window does not say which injector answers a component.
- A project with more than 10,000 facts is read up to there, and the window says so. That is about 2,000 services with four questions each.
- The [Frameworks](./frameworks.md) window lists the same registrations without bringing them together, and works with this extension off.
