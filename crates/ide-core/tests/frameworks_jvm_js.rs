//! P4-021: framework facts of a Spring Boot service with JPA, and of a
//! JavaScript workspace with an Express server, a React app, an Angular
//! app and a Vue app, through the same host as the .NET modules (P4-020).
//!
//! The fixtures are real projects: the ignored tests at the end build
//! the Spring service with Maven for Spring Boot 3 and 4, and install
//! and type-check the JavaScript workspace with npm and TypeScript.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::frameworks::{FrameworkReport, LinkTarget, ReportState};
use ide_core::languages::frameworks::{Basis, FactKind};
use ide_core::{Ide, IdeOptions, ProjectsState};

const SPRING_BOOT_3: &str = "3.5.16";
const SPRING_BOOT_4: &str = "4.2.1";

fn pom(boot: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <parent>
    <groupId>org.springframework.boot</groupId>
    <artifactId>spring-boot-starter-parent</artifactId>
    <version>{boot}</version>
  </parent>
  <groupId>shop</groupId>
  <artifactId>shop</artifactId>
  <version>1.0.0</version>
  <properties>
    <java.version>21</java.version>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.springframework.boot</groupId>
      <artifactId>spring-boot-starter-web</artifactId>
    </dependency>
    <dependency>
      <groupId>org.springframework.boot</groupId>
      <artifactId>spring-boot-starter-data-jpa</artifactId>
    </dependency>
    <dependency>
      <groupId>com.h2database</groupId>
      <artifactId>h2</artifactId>
      <scope>runtime</scope>
    </dependency>
  </dependencies>
</project>
"#
    )
}

const JAVA: &[(&str, &str)] = &[
    (
        "ShopApplication.java",
        r#"package shop;

import org.springframework.boot.SpringApplication;
import org.springframework.boot.autoconfigure.SpringBootApplication;
import org.springframework.boot.context.properties.ConfigurationPropertiesScan;

@SpringBootApplication
@ConfigurationPropertiesScan
public class ShopApplication {
    public static void main(String[] args) {
        SpringApplication.run(ShopApplication.class, args);
    }
}
"#,
    ),
    (
        "web/OrderController.java",
        r#"package shop.web;

import java.util.List;
import org.springframework.beans.factory.annotation.Value;
import org.springframework.web.bind.annotation.*;
import shop.orders.Order;
import shop.orders.OrderService;

@RestController
@RequestMapping("/api/orders")
public class OrderController {
    private final OrderService orders;
    private final int pageSize;

    public OrderController(OrderService orders, @Value("${shop.page-size:20}") int pageSize) {
        this.orders = orders;
        this.pageSize = pageSize;
    }

    @GetMapping("/{id}")
    public Order get(@PathVariable long id) {
        return orders.find(id);
    }

    @GetMapping
    public List<Order> list() {
        return orders.all(pageSize);
    }

    @PostMapping
    public Order create(@RequestBody Order order) {
        return orders.save(order);
    }
}
"#,
    ),
    (
        "orders/OrderService.java",
        r#"package shop.orders;

import java.util.List;

public interface OrderService {
    Order find(long id);
    List<Order> all(int limit);
    Order save(Order order);
}
"#,
    ),
    (
        "orders/JpaOrderService.java",
        r#"package shop.orders;

import java.time.Clock;
import java.util.List;
import org.springframework.data.domain.PageRequest;
import org.springframework.stereotype.Service;

@Service
public class JpaOrderService implements OrderService {
    private final OrderRepository repository;
    private final Clock clock;

    public JpaOrderService(OrderRepository repository, Clock clock) {
        this.repository = repository;
        this.clock = clock;
    }

    @Override
    public Order find(long id) {
        return repository.findById(id).orElseThrow();
    }

    @Override
    public List<Order> all(int limit) {
        return repository.findAll(PageRequest.of(0, limit)).getContent();
    }

    @Override
    public Order save(Order order) {
        order.setPlacedAt(clock.instant());
        return repository.save(order);
    }
}
"#,
    ),
    (
        "orders/Order.java",
        r#"package shop.orders;

import jakarta.persistence.*;
import java.time.Instant;
import java.util.ArrayList;
import java.util.List;

@Entity
@Table(name = "orders")
public class Order {
    @Id
    @GeneratedValue
    private Long id;

    private Instant placedAt;

    @OneToMany(mappedBy = "order", cascade = CascadeType.ALL)
    private List<OrderItem> items = new ArrayList<>();

    public Long getId() { return id; }
    public Instant getPlacedAt() { return placedAt; }
    public void setPlacedAt(Instant placedAt) { this.placedAt = placedAt; }
    public List<OrderItem> getItems() { return items; }
}
"#,
    ),
    (
        "orders/OrderItem.java",
        r#"package shop.orders;

import jakarta.persistence.*;

@Entity
public class OrderItem {
    @Id
    @GeneratedValue
    private Long id;

    @ManyToOne
    private Order order;

    private String sku;
}
"#,
    ),
    (
        "orders/OrderRepository.java",
        r#"package shop.orders;

import org.springframework.data.jpa.repository.JpaRepository;

public interface OrderRepository extends JpaRepository<Order, Long> {
}
"#,
    ),
    (
        "config/ShopConfig.java",
        r#"package shop.config;

import java.time.Clock;
import org.springframework.context.annotation.Bean;
import org.springframework.context.annotation.Configuration;

@Configuration
public class ShopConfig {
    @Bean
    public Clock clock() {
        return Clock.systemUTC();
    }
}
"#,
    ),
    (
        "config/ShopProperties.java",
        r#"package shop.config;

import org.springframework.boot.context.properties.ConfigurationProperties;

@ConfigurationProperties(prefix = "shop")
public record ShopProperties(String name, int pageSize) {
}
"#,
    ),
];

fn spring(root: &Path, boot: &str) {
    fs::write(root.join("pom.xml"), pom(boot)).unwrap();
    let src = root.join("src/main/java/shop");
    for (rel, text) in JAVA {
        let path = src.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let resources = root.join("src/main/resources");
    fs::create_dir_all(&resources).unwrap();
    fs::write(
        resources.join("application.properties"),
        "shop.name=Shop\nshop.page-size=20\n",
    )
    .unwrap();
}

/// The JavaScript workspace: Express, React, Angular and Vue packages.
const WEB: &[(&str, &str)] = &[
    (
        "package.json",
        r#"{
  "name": "web",
  "private": true,
  "workspaces": ["server", "react-app", "angular-app", "vue-app"],
  "devDependencies": { "typescript": "~6.0.0" }
}
"#,
    ),
    (
        "server/package.json",
        r#"{
  "name": "server",
  "private": true,
  "type": "module",
  "main": "dist/server.js",
  "engines": { "node": ">=22" },
  "scripts": { "build": "tsc -p .", "start": "node dist/server.js" },
  "dependencies": { "express": "^5.1.0" },
  "devDependencies": { "@types/express": "^5.0.0", "@types/node": "^24.0.0" }
}
"#,
    ),
    (
        "server/tsconfig.json",
        r#"{ "compilerOptions": { "strict": true, "module": "nodenext", "target": "es2022", "rootDir": "src", "outDir": "dist", "types": ["node"] }, "include": ["src"] }
"#,
    ),
    (
        "server/src/server.ts",
        r#"import express from "express";
import { getOrder, listOrders } from "./orders.js";

const app = express();
const api = express.Router();

app.get("/health", (_req, res) => {
  res.send("ok");
});
api.get("/orders", listOrders);
api.get("/orders/:id", getOrder);
app.use("/api", api);

app.listen(3000);
"#,
    ),
    (
        "server/src/orders.ts",
        r#"import type { Request, Response } from "express";

export function listOrders(_req: Request, res: Response): void {
  res.json([]);
}

export function getOrder(req: Request, res: Response): void {
  res.json({ id: req.params.id });
}
"#,
    ),
    (
        "react-app/package.json",
        r#"{
  "name": "react-app",
  "private": true,
  "type": "module",
  "scripts": { "check": "tsc -p ." },
  "dependencies": { "react": "^19.1.0", "react-dom": "^19.1.0", "react-router": "^7.6.0" },
  "devDependencies": { "@types/react": "^19.1.0", "@types/react-dom": "^19.1.0" }
}
"#,
    ),
    (
        "react-app/tsconfig.json",
        r#"{ "compilerOptions": { "strict": true, "jsx": "react-jsx", "module": "esnext", "moduleResolution": "bundler", "target": "es2022", "noEmit": true, "allowImportingTsExtensions": true }, "include": ["src"] }
"#,
    ),
    (
        "react-app/src/App.tsx",
        r#"import { Routes, Route } from "react-router";
import OrderList from "./OrderList.tsx";

export interface AppProps {
  title: string;
}

export function App({ title }: AppProps) {
  return (
    <Routes>
      <Route path="/" element={<Home title={title} />} />
      <Route path="/orders" element={<OrderList />} />
    </Routes>
  );
}

function Home({ title }: AppProps) {
  return <h1>{title}</h1>;
}
"#,
    ),
    (
        "react-app/src/OrderList.tsx",
        r#"export default function OrderList() {
  return <ul />;
}
"#,
    ),
    (
        "angular-app/package.json",
        r#"{
  "name": "angular-app",
  "private": true,
  "scripts": { "check": "tsc -p ." },
  "dependencies": {
    "@angular/common": "^22.0.0",
    "@angular/compiler": "^22.0.0",
    "@angular/core": "^22.0.0",
    "@angular/platform-browser": "^22.0.0",
    "@angular/router": "^22.0.0",
    "rxjs": "^7.8.0"
  }
}
"#,
    ),
    (
        "angular-app/tsconfig.json",
        r#"{ "compilerOptions": { "strict": true, "module": "esnext", "moduleResolution": "bundler", "target": "es2022", "noEmit": true, "experimentalDecorators": true }, "include": ["src"] }
"#,
    ),
    (
        "angular-app/src/app/orders.component.ts",
        r#"import { Component } from "@angular/core";
import { OrderService } from "./order.service";

@Component({ selector: "app-orders", templateUrl: "./orders.component.html" })
export class OrdersComponent {
  constructor(private readonly orders: OrderService) {}

  get count(): number {
    return this.orders.all().length;
  }
}

export default OrdersComponent;
"#,
    ),
    (
        "angular-app/src/app/orders.component.html",
        "<p>{{ count }} orders</p>\n",
    ),
    (
        "angular-app/src/app/order.service.ts",
        r#"import { Injectable } from "@angular/core";
import { HttpClient } from "@angular/common/http";
import { inject } from "@angular/core";

@Injectable({ providedIn: "root" })
export class OrderService {
  private readonly http = inject(HttpClient);

  all(): string[] {
    return [];
  }
}
"#,
    ),
    (
        "angular-app/src/app/app.routes.ts",
        r#"import { Routes } from "@angular/router";
import { OrdersComponent } from "./orders.component";

export const routes: Routes = [
  { path: "", redirectTo: "orders", pathMatch: "full" },
  { path: "orders", component: OrdersComponent },
  { path: "lazy", loadComponent: () => import("./orders.component") },
];
"#,
    ),
    (
        "vue-app/package.json",
        r#"{
  "name": "vue-app",
  "private": true,
  "type": "module",
  "scripts": { "check": "vue-tsc -p ." },
  "dependencies": { "vue": "^3.5.0", "vue-router": "^4.5.0" },
  "devDependencies": { "vue-tsc": "^3.0.0" }
}
"#,
    ),
    (
        "vue-app/tsconfig.json",
        r#"{ "compilerOptions": { "strict": true, "module": "esnext", "moduleResolution": "bundler", "target": "es2022", "noEmit": true }, "include": ["src/**/*.ts", "src/**/*.vue"] }
"#,
    ),
    (
        "vue-app/src/router.ts",
        r#"import { createRouter, createWebHistory } from "vue-router";
import HomeView from "./views/HomeView.vue";

export default createRouter({
  history: createWebHistory(),
  routes: [
    { path: "/", component: HomeView },
    { path: "/orders/:id", component: () => import("./views/OrderView.vue") },
  ],
});
"#,
    ),
    (
        "vue-app/src/views/HomeView.vue",
        "<script setup lang=\"ts\">\nconst title = \"Shop\";\n</script>\n\n<template>\n  <h1>{{ title }}</h1>\n</template>\n",
    ),
    (
        "vue-app/src/views/OrderView.vue",
        "<script setup lang=\"ts\">\nconst props = defineProps<{ id: string }>();\n</script>\n\n<template>\n  <p>Order {{ props.id }}</p>\n</template>\n",
    ),
];

fn web(root: &Path) {
    for (rel, text) in WEB {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    ide: Ide,
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn fixture(write: impl FnOnce(&Path)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    fs::create_dir_all(&root).unwrap();
    write(&root);
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch.native = false;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    Fixture {
        _dir: dir,
        root,
        ide,
    }
}

fn report(f: &mut Fixture, file: &str) -> FrameworkReport {
    let id = f
        .ide
        .framework_project_of(&f.root.join(file))
        .unwrap_or_else(|| panic!("the project of {file}"));
    f.ide.request_framework_facts(&id).unwrap();
    wait(&mut f.ide, "the framework scan", |ide| {
        ide.framework_report()
            .is_some_and(|r| r.state != ReportState::Running)
    });
    f.ide.framework_report().unwrap().clone()
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/")
}

/// `(name, link)` rows of a kind, the link as `file:line name`.
fn linked(r: &FrameworkReport, root: &Path, kind: FactKind) -> Vec<(String, String)> {
    r.of_kind(kind)
        .map(|(_, f)| {
            let to = match &f.link {
                Some(LinkTarget::Resolved(p)) => {
                    format!("{}:{} {}", rel(root, &p.path), p.line, p.name)
                }
                Some(LinkTarget::Ambiguous(_)) => "ambiguous".into(),
                Some(LinkTarget::Unresolved(why)) => format!("unresolved: {why}"),
                None => "-".into(),
            };
            (f.name.clone(), to)
        })
        .collect()
}

#[test]
fn spring_boot_and_jpa_are_detected_with_their_versions() {
    for (boot, major) in [(SPRING_BOOT_3, "3"), (SPRING_BOOT_4, "4")] {
        let mut f = fixture(|root| spring(root, boot));
        let r = report(&mut f, "src/main/java/shop/ShopApplication.java");
        let found: Vec<(&str, Option<&str>, Option<bool>)> = r
            .frameworks
            .iter()
            .map(|d| (d.name, d.version.as_deref(), d.version_supported()))
            .collect();
        assert_eq!(
            found,
            vec![
                ("Spring Boot", Some(major), Some(true)),
                ("Jakarta Persistence (JPA)", Some("3"), Some(true)),
            ],
            "Spring Boot {boot}"
        );
        assert!(r.facts.iter().all(|f| f.basis == Basis::Convention));
        assert!(r.findings.is_empty(), "{:?}", r.findings);
    }
}

#[test]
fn spring_mappings_lead_to_handlers_and_injection_to_types() {
    let mut f = fixture(|root| spring(root, SPRING_BOOT_4));
    let r = report(&mut f, "src/main/java/shop/web/OrderController.java");
    let java = "src/main/java/shop";
    assert_eq!(
        linked(&r, &f.root, FactKind::Endpoint),
        vec![
            (
                "GET /api/orders/{id}".into(),
                format!("{java}/web/OrderController.java:20 get")
            ),
            (
                "GET /api/orders".into(),
                format!("{java}/web/OrderController.java:25 list")
            ),
            (
                "POST /api/orders".into(),
                format!("{java}/web/OrderController.java:30 create")
            ),
        ]
    );
    assert_eq!(
        linked(&r, &f.root, FactKind::Injection),
        vec![
            (
                "OrderRepository".into(),
                format!("{java}/orders/OrderRepository.java:4 OrderRepository")
            ),
            (
                "Clock".into(),
                "unresolved: Clock is not declared in the project".into()
            ),
            (
                "OrderService".into(),
                format!("{java}/orders/OrderService.java:4 OrderService")
            ),
        ]
    );
    let services: Vec<(String, String)> = r
        .of_kind(FactKind::Service)
        .map(|(_, s)| (s.name.clone(), s.detail.clone()))
        .collect();
    assert_eq!(
        services,
        vec![
            ("ShopConfig".to_string(), "@Configuration bean".to_string()),
            ("clock".into(), "@Bean Clock from ShopConfig.clock".into()),
            (
                "JpaOrderService".into(),
                "@Service bean, implements OrderService".into()
            ),
            ("OrderController".into(), "@RestController bean".into()),
        ]
    );
    let config: Vec<String> = r
        .of_kind(FactKind::ConfigBinding)
        .map(|(_, c)| c.name.clone())
        .collect();
    assert_eq!(config, ["shop.*", "shop.page-size"]);
}

#[test]
fn jpa_entities_relationships_and_repositories_are_listed() {
    let mut f = fixture(|root| spring(root, SPRING_BOOT_3));
    let r = report(&mut f, "src/main/java/shop/orders/Order.java");
    let java = "src/main/java/shop";
    assert_eq!(
        linked(&r, &f.root, FactKind::Entity),
        vec![
            ("Order".into(), format!("{java}/orders/Order.java:9 Order")),
            (
                "Order.items".into(),
                format!("{java}/orders/OrderItem.java:5 OrderItem")
            ),
            (
                "OrderItem".into(),
                format!("{java}/orders/OrderItem.java:5 OrderItem")
            ),
            (
                "OrderItem.order".into(),
                format!("{java}/orders/Order.java:9 Order")
            ),
        ]
    );
    assert_eq!(
        linked(&r, &f.root, FactKind::DataContext),
        vec![(
            "OrderRepository".into(),
            format!("{java}/orders/Order.java:9 Order")
        )]
    );
}

#[test]
fn the_javascript_workspace_lists_each_frameworks_facts() {
    let mut f = fixture(web);
    let r = report(&mut f, "server/src/server.ts");
    let names: Vec<(&str, Option<&str>)> = r
        .frameworks
        .iter()
        .map(|d| (d.name, d.version.as_deref()))
        .collect();
    assert_eq!(
        names,
        vec![
            // The root names no engines.node; the server package does.
            ("Node.js packages", Some("22")),
            ("Express", Some("5")),
            ("React", Some("19")),
            ("Angular", Some("22")),
            ("Vue", Some("3")),
        ]
    );
    let endpoints = linked(&r, &f.root, FactKind::Endpoint);
    for expected in [
        (
            "GET /health".to_string(),
            "server/src/server.ts:6 handler".to_string(),
        ),
        (
            "GET /orders".into(),
            "server/src/orders.ts:2 listOrders".into(),
        ),
        (
            "GET /orders/:id".into(),
            "server/src/orders.ts:6 getOrder".into(),
        ),
        (
            "/orders".into(),
            "react-app/src/OrderList.tsx:0 OrderList".into(),
        ),
        ("/".into(), "react-app/src/App.tsx:16 Home".into()),
        (
            "/orders".into(),
            "angular-app/src/app/orders.component.ts:4 OrdersComponent".into(),
        ),
        // An extensionless lazy import names the `.ts` file.
        (
            "/lazy".into(),
            "angular-app/src/app/orders.component.ts:0 orders.component.ts".into(),
        ),
        (
            "/".into(),
            "vue-app/src/views/HomeView.vue:0 HomeView.vue".into(),
        ),
        (
            "/orders/:id".into(),
            "vue-app/src/views/OrderView.vue:0 OrderView.vue".into(),
        ),
    ] {
        assert!(
            endpoints.contains(&expected),
            "{expected:?} in {endpoints:#?}"
        );
    }
    let components = linked(&r, &f.root, FactKind::Component);
    for expected in [
        ("App".to_string(), "react-app/src/App.tsx:7 App".to_string()),
        (
            "OrderList".into(),
            "react-app/src/OrderList.tsx:0 OrderList".into(),
        ),
        (
            "<app-orders>".into(),
            "angular-app/src/app/orders.component.ts:4 OrdersComponent".into(),
        ),
        (
            "OrdersComponent template".into(),
            "angular-app/src/app/orders.component.html:0 orders.component.html".into(),
        ),
        (
            "OrderView".into(),
            "vue-app/src/views/OrderView.vue:4 OrderView".into(),
        ),
    ] {
        assert!(
            components.contains(&expected),
            "{expected:?} in {components:#?}"
        );
    }
    let injection = linked(&r, &f.root, FactKind::Injection);
    assert!(injection.contains(&(
        "OrderService".into(),
        "angular-app/src/app/order.service.ts:5 OrderService".into()
    )));
    let scripts: Vec<String> = r
        .of_kind(FactKind::LaunchProfile)
        .filter(|(_, p)| p.place.path.starts_with(f.root.join("server")))
        .map(|(_, p)| p.name.clone())
        .collect();
    // In file order: "main" comes before "scripts".
    assert_eq!(
        scripts,
        ["main: dist/server.js", "npm run build", "npm run start"]
    );
}

#[test]
#[ignore = "requires Maven, a JDK 21 and Maven Central"]
fn the_spring_fixture_builds_for_spring_boot_3_and_4() {
    for boot in [SPRING_BOOT_3, SPRING_BOOT_4] {
        let dir = tempfile::tempdir().unwrap();
        spring(dir.path(), boot);
        let out = std::process::Command::new(if cfg!(windows) { "mvn.cmd" } else { "mvn" })
            .args(["-q", "-B", "compile"])
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "Spring Boot {boot}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            dir.path()
                .join("target/classes/shop/web/OrderController.class")
                .exists()
        );
    }
}

#[test]
#[ignore = "requires Node.js, npm and the npm registry"]
fn the_javascript_fixture_installs_and_type_checks() {
    let dir = tempfile::tempdir().unwrap();
    web(dir.path());
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let run = |args: &[&str], cwd: &Path| {
        let out = std::process::Command::new(npm)
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "npm {args:?} in {}: {}{}",
            cwd.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(
        &["install", "--no-audit", "--no-fund", "--ignore-scripts"],
        dir.path(),
    );
    run(&["run", "build", "--workspace", "server"], dir.path());
    for package in ["react-app", "angular-app", "vue-app"] {
        run(&["run", "check", "--workspace", package], dir.path());
    }
    assert!(dir.path().join("server/dist/server.js").exists());
}
