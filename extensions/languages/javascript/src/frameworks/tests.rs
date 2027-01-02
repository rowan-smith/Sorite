use ide_language_api::frameworks::{
    FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_language_api::project_model::ProjectFacts;

use super::angular::Angular;
use super::express::Express;
use super::node::Node;
use super::react::React;
use super::vue::Vue;

fn facts(module: &dyn FrameworkModule, rel: &str, text: &str) -> Vec<FrameworkFact> {
    let none = Vec::new;
    let input = FileInput {
        rel,
        text,
        declarations: &none,
    };
    let mut out = Vec::new();
    module.facts(&input, &mut out);
    out
}

fn rows(facts: &[FrameworkFact], kind: FactKind) -> Vec<(String, String)> {
    facts
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| (f.name.clone(), f.detail.clone()))
        .collect()
}

fn links(facts: &[FrameworkFact], kind: FactKind) -> Vec<Option<FactLink>> {
    facts
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| match &f.link {
            Some(FactLink::Here { name, .. }) => Some(FactLink::Here {
                name: name.clone(),
                line: 0,
                character: 0,
            }),
            other => other.clone(),
        })
        .collect()
}

fn detect(module: &dyn FrameworkModule, json: &str) -> Option<(Option<String>, String)> {
    let facts = ProjectFacts::default();
    let input = ProjectInput {
        file: Some(("package.json", json)),
        target_frameworks: &[],
        facts: &facts,
    };
    module.detect(&input).map(|d| (d.version, d.evidence))
}

const PACKAGE: &str = r#"{
  "name": "shop",
  "main": "dist/server.js",
  "bin": { "shop": "bin/shop.js" },
  "engines": { "node": ">=22" },
  "scripts": { "dev": "vite", "start": "node dist/server.js" },
  "dependencies": { "express": "^5.1.0", "react": "^19.1.0", "vue": "~3.5.0", "@angular/core": "^22.0.0" }
}"#;

#[test]
fn detection_reads_dependency_majors() {
    assert_eq!(
        detect(&Express, PACKAGE),
        Some((Some("5".into()), "express ^5.1.0 in package.json".into()))
    );
    assert_eq!(detect(&React, PACKAGE).unwrap().0.as_deref(), Some("19"));
    assert_eq!(detect(&Vue, PACKAGE).unwrap().0.as_deref(), Some("3"));
    assert_eq!(detect(&Angular, PACKAGE).unwrap().0.as_deref(), Some("22"));
    assert_eq!(detect(&Node, PACKAGE).unwrap().0.as_deref(), Some("22"));
    assert_eq!(detect(&Express, r#"{"name":"x"}"#), None);
    assert_eq!(detect(&React, "not json"), None);
}

#[test]
fn package_scripts_and_entry_points_are_launch_profiles() {
    let found = facts(&Node, "web/package.json", PACKAGE);
    assert_eq!(
        rows(&found, FactKind::LaunchProfile),
        [
            ("npm run dev".to_string(), "script: vite".to_string()),
            ("npm run start".into(), "script: node dist/server.js".into()),
            ("main: dist/server.js".into(), "entry point".into()),
            ("bin shop: bin/shop.js".into(), "entry point".into()),
        ]
    );
    assert_eq!(
        found[2].link,
        Some(FactLink::File {
            path: "web/dist/server.js".into()
        })
    );
    // The script's own line.
    assert_eq!(found[0].line, 5);
}

#[test]
fn express_routes_follow_receivers_and_route_chains() {
    let src = r#"
import express from "express";
import { getOrder } from "./handlers.js";
import orders from "./orders.js";
const server = express();
const api = express.Router();
server.get("/health", (req, res) => res.send("ok"));
api.get("/orders/:id", auth, getOrder);
api.route("/orders").post(controller.create);
server.use("/api", api);
server.use(express.json());
other.get("/not-express", x);
// server.get("/comment", x)
"#;
    let found = facts(&Express, "src/server.ts", src);
    assert_eq!(
        rows(&found, FactKind::Endpoint),
        [
            ("GET /health".to_string(), "inline handler".to_string()),
            (
                "GET /orders/:id".into(),
                "getOrder, after 1 middleware".into()
            ),
            ("POST /orders".into(), "controller.create".into()),
            ("USE /api".into(), "mounts api".into()),
        ]
    );
    let l = links(&found, FactKind::Endpoint);
    assert!(matches!(&l[0], Some(FactLink::Here { .. })));
    assert_eq!(
        l[1],
        Some(FactLink::Symbol {
            name: "getOrder".into()
        })
    );
    assert_eq!(
        l[2],
        Some(FactLink::Member {
            owner: None,
            name: "create".into()
        })
    );
}

#[test]
fn react_components_and_routes_are_listed() {
    let src = r#"
import { memo } from "react";
import Orders from "./Orders.tsx";
import { createBrowserRouter, Routes, Route } from "react-router";
export function App({ title }: AppProps) {
  return (
    <Routes>
      <Route path="/shop" element={<Layout />}>
        <Route path="orders" element={<Orders />} />
      </Route>
    </Routes>
  );
}
const Badge = memo((props: BadgeProps) => <span>{props.n}</span>);
const helper = () => <b />;
function notAComponent() { return 1; }
export const router = createBrowserRouter([
  { path: "/", element: <Home />, children: [{ path: "cart", Component: Cart }] },
]);
"#;
    let found = facts(&React, "src/App.tsx", src);
    assert_eq!(
        rows(&found, FactKind::Component),
        [
            (
                "App".to_string(),
                "function component, props AppProps".to_string()
            ),
            (
                "Badge".into(),
                "function component, props BadgeProps".into()
            ),
        ]
    );
    assert_eq!(
        rows(&found, FactKind::Endpoint),
        [
            (
                "/shop".to_string(),
                "React Router route to Layout".to_string()
            ),
            ("/shop/orders".into(), "React Router route to Orders".into()),
            ("/".into(), "React Router route to Home".into()),
            ("/cart".into(), "React Router route to Cart".into()),
        ]
    );
    let l = links(&found, FactKind::Endpoint);
    assert_eq!(
        l[1],
        Some(FactLink::Symbol {
            name: "Orders".into()
        })
    );
    assert_eq!(
        l[3],
        Some(FactLink::Symbol {
            name: "Cart".into()
        })
    );
}

#[test]
fn angular_components_services_injection_and_routes() {
    let src = r#"
import { Component, Injectable, inject } from "@angular/core";
import { Routes } from "@angular/router";
import { OrdersComponent } from "./orders.component";

@Component({ selector: "app-orders", templateUrl: "./orders.component.html" })
export class OrdersComponent {
  private http = inject(HttpClient);
  constructor(private orders: OrderService, private readonly log: Logger<string>) {}
}

@Injectable({ providedIn: "root" })
export class OrderService {}

class Plain { constructor(private x: Thing) {} }

export const routes: Routes = [
  { path: "", redirectTo: "orders", pathMatch: "full" },
  { path: "orders", component: OrdersComponent },
  { path: "admin", loadComponent: () => import("./admin/admin.component").then(m => m.AdminComponent) },
];
"#;
    let found = facts(&Angular, "src/app/app.ts", src);
    assert_eq!(
        rows(&found, FactKind::Component),
        [
            (
                "<app-orders>".to_string(),
                "component OrdersComponent, template ./orders.component.html".to_string()
            ),
            (
                "OrdersComponent template".into(),
                "./orders.component.html".into()
            ),
        ]
    );
    assert_eq!(
        rows(&found, FactKind::Service),
        [(
            "OrderService".to_string(),
            "@Injectable, provided in root".to_string()
        )]
    );
    assert_eq!(
        rows(&found, FactKind::Injection),
        [
            (
                "OrderService".to_string(),
                "constructor of OrdersComponent, parameter orders".to_string()
            ),
            (
                "Logger".into(),
                "constructor of OrdersComponent, parameter log".into()
            ),
            ("HttpClient".into(), "inject() in OrdersComponent".into()),
        ]
    );
    assert_eq!(
        rows(&found, FactKind::Endpoint),
        [
            ("/".to_string(), "redirect to orders".to_string()),
            ("/orders".into(), "route to OrdersComponent".into()),
            (
                "/admin".into(),
                "lazy route (loadComponent ./admin/admin.component)".into()
            ),
        ]
    );
    let l = links(&found, FactKind::Endpoint);
    assert_eq!(
        l[1],
        Some(FactLink::Type {
            name: "OrdersComponent".into()
        })
    );
    assert_eq!(
        l[2],
        Some(FactLink::Type {
            name: "AdminComponent".into()
        })
    );
    let template = found
        .iter()
        .find(|f| f.name == "OrdersComponent template")
        .unwrap();
    assert_eq!(
        template.link,
        Some(FactLink::File {
            path: "src/app/orders.component.html".into()
        })
    );
}

#[test]
fn vue_components_and_routes_are_listed() {
    let sfc = "<script setup lang=\"ts\">\nconst props = defineProps<{ id: number }>()\n</script>\n\n<template>\n  <h1>{{ props.id }}</h1>\n</template>\n";
    let found = facts(&Vue, "src/views/OrderView.vue", sfc);
    assert_eq!(
        rows(&found, FactKind::Component),
        [(
            "OrderView".to_string(),
            "single-file component, <script setup>, props <{ id: number }>()".to_string()
        )]
    );
    assert_eq!(found[0].line, 4);
    let router = r#"
import { createRouter, createWebHistory } from "vue-router";
import HomeView from "../views/HomeView.vue";
export default createRouter({
  history: createWebHistory(),
  routes: [
    { path: "/", name: "home", component: HomeView },
    { path: "/orders/:id", component: () => import("../views/OrderView.vue") },
  ],
});
"#;
    let found = facts(&Vue, "src/router/index.ts", router);
    assert_eq!(
        rows(&found, FactKind::Endpoint),
        [
            ("/".to_string(), "Vue Router route to HomeView".to_string()),
            (
                "/orders/:id".into(),
                "Vue Router route, lazy ../views/OrderView.vue".into()
            ),
        ]
    );
    let l = links(&found, FactKind::Endpoint);
    assert_eq!(
        l[0],
        Some(FactLink::File {
            path: "src/views/HomeView.vue".into()
        })
    );
    assert_eq!(
        l[1],
        Some(FactLink::File {
            path: "src/views/OrderView.vue".into()
        })
    );
}

#[test]
fn angular_providers_and_questions_are_told_apart() {
    use ide_language_api::injection::{Lifetime, Wiring};
    let src = r#"
import { Component, Injectable, inject } from "@angular/core";
@Injectable() export class Orders {}
@Injectable({ providedIn: "root" }) export class Clock {}
@Component({ selector: "a", providers: [Orders, { provide: LOG, useValue: console }] })
export class Page {
  constructor(private orders: Orders, @Optional() @Inject(LOG) log: Logger) {}
  private clock = inject(Clock, { optional: true });
}
bootstrapApplication(Page, { providers: [{ provide: Clock, useClass: FastClock }, ...shared, provideRouter([])] });
"#;
    let found = facts(&Angular, "src/app.ts", src);
    let rows: Vec<String> = (found.iter())
        .filter_map(|f| match f.wiring.as_deref()? {
            Wiring::Provides(p) => Some(format!(
                "{} <- {} {}",
                p.services[0],
                p.implementation.as_deref().unwrap_or("?"),
                match p.lifetime {
                    Some(Lifetime::Application) => "application",
                    Some(Lifetime::Scope) => "component",
                    _ => "-",
                }
            )),
            Wiring::Asks(a) => Some(format!(
                "{} asks {}{}",
                a.consumer,
                a.service,
                if a.optional { " optional" } else { "" }
            )),
            Wiring::Unread(why) => Some(why.what.clone()),
        })
        .collect();
    assert_eq!(
        rows,
        [
            "Clock <- Clock application",
            "Page <- Page -",
            "Page asks Orders",
            "Page asks LOG optional",
            "Page asks Clock optional",
            "Orders <- Orders component",
            "LOG <- ? component",
            "Clock <- FastClock application",
            "...shared is a list of providers",
        ],
        "a class without `providedIn` is registered by nobody yet"
    );
}
