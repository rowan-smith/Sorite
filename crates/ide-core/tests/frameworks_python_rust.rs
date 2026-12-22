//! P4-022: framework facts of a Django site, a FastAPI service with
//! SQLAlchemy models, a Flask app with Flask-SQLAlchemy and an Axum
//! service, through the same host as the .NET, Java and JavaScript
//! modules (P4-020, P4-021).
//!
//! The fixtures are real projects: the ignored tests at the end install
//! the Python packages in a virtual environment and run Django's system
//! check and import the apps, and build the Axum service with Cargo.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::frameworks::{FrameworkReport, LinkTarget, ReportState};
use ide_core::languages::frameworks::FactKind;
use ide_core::{Ide, IdeOptions, ProjectsState};

const DJANGO: &[(&str, &str)] = &[
    (
        "pyproject.toml",
        "[project]\nname = \"site\"\nversion = \"1.0\"\nrequires-python = \">=3.12\"\ndependencies = [\"Django>=6.1,<7\"]\n",
    ),
    (
        "manage.py",
        r#"import os
import sys

if __name__ == "__main__":
    os.environ.setdefault("DJANGO_SETTINGS_MODULE", "shop.settings")
    from django.core.management import execute_from_command_line

    execute_from_command_line(sys.argv)
"#,
    ),
    ("shop/__init__.py", ""),
    (
        "shop/settings.py",
        r#"SECRET_KEY = "fixture-only"
DEBUG = True
ALLOWED_HOSTS = []
INSTALLED_APPS = [
    "django.contrib.contenttypes",
    "django.contrib.auth",
    "orders",
]
ROOT_URLCONF = "shop.urls"
DATABASES = {"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": "db.sqlite3"}}
DEFAULT_AUTO_FIELD = "django.db.models.BigAutoField"
USE_TZ = True
"#,
    ),
    (
        "shop/urls.py",
        r#"from django.urls import include, path

urlpatterns = [
    path("orders/", include("orders.urls")),
]
"#,
    ),
    ("orders/__init__.py", ""),
    (
        "orders/models.py",
        r#"from django.db import models


class Customer(models.Model):
    name = models.CharField(max_length=100)


class Order(models.Model):
    customer = models.ForeignKey(Customer, on_delete=models.CASCADE, related_name="orders")
    total = models.DecimalField(max_digits=10, decimal_places=2)
"#,
    ),
    (
        "orders/views.py",
        r#"from django.http import JsonResponse
from django.views import View


def order_list(request):
    return JsonResponse({"orders": []})


class OrderDetail(View):
    def get(self, request, pk):
        return JsonResponse({"id": pk})
"#,
    ),
    (
        "orders/urls.py",
        r#"from django.urls import path

from . import views

urlpatterns = [
    path("", views.order_list, name="orders"),
    path("<int:pk>/", views.OrderDetail.as_view(), name="order"),
]
"#,
    ),
];

const FASTAPI: &[(&str, &str)] = &[
    (
        "pyproject.toml",
        "[project]\nname = \"api\"\nversion = \"1.0\"\nrequires-python = \">=3.12\"\ndependencies = [\"fastapi==0.168.4\", \"pydantic-settings>=2\", \"SQLAlchemy>=2.1\"]\n",
    ),
    ("app/__init__.py", ""),
    (
        "app/main.py",
        r#"from typing import Annotated

from fastapi import APIRouter, Depends, FastAPI
from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_prefix="SHOP_")
    database_url: str = "sqlite://"


def get_db():
    yield None


app = FastAPI()
router = APIRouter(prefix="/orders")


@router.get("/{order_id}")
def read_order(order_id: int, db: Annotated[object, Depends(get_db)]):
    return {"id": order_id}


@router.post("/")
def create_order(db=Depends(get_db)):
    return {}


app.include_router(router)
"#,
    ),
    (
        "app/models.py",
        r#"from sqlalchemy import ForeignKey
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column, relationship


class Base(DeclarativeBase):
    pass


class Order(Base):
    __tablename__ = "orders"
    id: Mapped[int] = mapped_column(primary_key=True)
    items: Mapped[list["OrderItem"]] = relationship(back_populates="order")


class OrderItem(Base):
    __tablename__ = "order_items"
    id: Mapped[int] = mapped_column(primary_key=True)
    order_id: Mapped[int] = mapped_column(ForeignKey("orders.id"))
    order: Mapped["Order"] = relationship(back_populates="items")
"#,
    ),
];

/// The project's pyproject names no dependencies; detection falls
/// through to the pinned requirements file.
const FLASK: &[(&str, &str)] = &[
    (
        "pyproject.toml",
        "[project]\nname = \"store\"\nversion = \"1.0\"\ndependencies = []\n",
    ),
    (
        "requirements.txt",
        "flask==3.1.3\nflask-sqlalchemy==3.1.1\n",
    ),
    ("web/__init__.py", ""),
    (
        "web/app.py",
        r#"from flask import Blueprint, Flask
from flask_sqlalchemy import SQLAlchemy

db = SQLAlchemy()


class Product(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    name = db.Column(db.String(80))


app = Flask(__name__)
app.config["SQLALCHEMY_DATABASE_URI"] = "sqlite://"
db.init_app(app)
catalog = Blueprint("catalog", __name__, url_prefix="/catalog")


@app.route("/")
def index():
    return "shop"


@catalog.get("/<int:product_id>")
def product(product_id):
    return str(product_id)


app.register_blueprint(catalog)
"#,
    ),
];

const AXUM: &[(&str, &str)] = &[
    (
        "Cargo.toml",
        "[package]\nname = \"orders\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\naxum = \"0.8.9\"\ntokio = { version = \"1\", features = [\"macros\", \"rt-multi-thread\"] }\n\n[workspace]\n",
    ),
    (
        "src/main.rs",
        r#"mod admin;
mod orders;

use axum::{Router, routing::get};

fn app() -> Router {
    Router::new()
        .route("/health", get(health))
        .nest(
            "/api",
            Router::new().route("/orders", get(orders::list).post(orders::create)),
        )
        .merge(admin::routes())
}

async fn health() -> &'static str {
    "ok"
}

#[tokio::main]
async fn main() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    axum::serve(listener, app()).await.unwrap();
}
"#,
    ),
    (
        "src/admin.rs",
        r#"use axum::{Router, routing::get};

// Its own `health`, on its own router: neither a duplicate route nor
// an ambiguous handler.
pub fn routes() -> Router {
    Router::new().route("/admin/health", get(health))
}

async fn health() -> &'static str {
    "admin ok"
}
"#,
    ),
    (
        "src/orders.rs",
        r#"pub async fn list() -> &'static str {
    "[]"
}

pub async fn create() -> &'static str {
    "{}"
}
"#,
    ),
];

fn write(root: &Path, files: &[(&str, &str)]) {
    for (rel, text) in files {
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

/// One workspace holding each fixture in its own folder.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    write(&root.join("site"), DJANGO);
    write(&root.join("api"), FASTAPI);
    write(&root.join("store"), FLASK);
    write(&root.join("orders"), AXUM);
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

fn frameworks(r: &FrameworkReport) -> Vec<(&str, Option<&str>)> {
    r.frameworks
        .iter()
        .map(|d| (d.name, d.version.as_deref()))
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn the_django_site_lists_urls_models_and_settings() {
    let mut f = fixture();
    let r = report(&mut f, "site/orders/views.py");
    assert_eq!(frameworks(&r), [("Django", Some("6"))]);
    assert_eq!(
        linked(&r, &f.root, FactKind::Endpoint),
        // Lines count from 0; the include links to the included module.
        pairs(&[
            ("/", "site/orders/views.py:4 order_list"),
            ("/<int:pk>/", "site/orders/views.py:8 OrderDetail"),
            ("/orders/", "site/orders/urls.py:0 urls.py"),
        ])
    );
    let entities = linked(&r, &f.root, FactKind::Entity);
    assert!(
        entities.contains(&(
            "Order.customer".into(),
            "site/orders/models.py:3 Customer".into()
        )),
        "{entities:?}"
    );
    let settings = linked(&r, &f.root, FactKind::ConfigBinding);
    assert!(
        settings.contains(&("ROOT_URLCONF".into(), "site/shop/urls.py:0 urls.py".into())),
        "{settings:?}"
    );
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

#[test]
fn the_fastapi_service_lists_operations_dependencies_and_models() {
    let mut f = fixture();
    let r = report(&mut f, "api/app/main.py");
    assert_eq!(
        frameworks(&r),
        [("FastAPI", Some("0.168")), ("SQLAlchemy", Some("2"))]
    );
    assert_eq!(
        linked(&r, &f.root, FactKind::Endpoint),
        pairs(&[
            ("GET /orders/{order_id}", "api/app/main.py:20 read_order"),
            ("POST /orders/", "api/app/main.py:25 create_order"),
            ("/", "-"),
        ])
    );
    assert_eq!(
        linked(&r, &f.root, FactKind::Injection),
        pairs(&[
            ("get_db", "api/app/main.py:11 get_db"),
            ("get_db", "api/app/main.py:11 get_db"),
        ])
    );
    let entities = linked(&r, &f.root, FactKind::Entity);
    assert!(
        entities.contains(&(
            "Order.items".into(),
            "api/app/models.py:14 OrderItem".into()
        )),
        "{entities:?}"
    );
}

#[test]
fn the_flask_app_lists_routes_blueprints_and_models() {
    let mut f = fixture();
    let r = report(&mut f, "store/web/app.py");
    assert_eq!(
        frameworks(&r),
        [("Flask", Some("3")), ("SQLAlchemy", Some("2"))]
    );
    let routes = linked(&r, &f.root, FactKind::Endpoint);
    assert_eq!(
        routes[..2],
        pairs(&[
            ("GET /", "store/web/app.py:18 index"),
            (
                "GET /catalog/<int:product_id>",
                "store/web/app.py:23 product"
            ),
        ])
    );
    let entities = linked(&r, &f.root, FactKind::Entity);
    assert!(
        entities.iter().any(|(name, _)| name == "Product"),
        "{entities:?}"
    );
}

#[test]
fn the_axum_service_lists_its_routes() {
    let mut f = fixture();
    let r = report(&mut f, "orders/src/main.rs");
    assert_eq!(frameworks(&r), [("Axum", Some("0.8"))]);
    assert_eq!(
        linked(&r, &f.root, FactKind::Endpoint),
        pairs(&[
            ("GET /admin/health", "orders/src/admin.rs:8 health"),
            ("GET /health", "orders/src/main.rs:15 health"),
            ("GET /api/orders", "orders/src/orders.rs:0 list"),
            ("POST /api/orders", "orders/src/orders.rs:4 create"),
        ])
    );
    assert!(r.findings.is_empty(), "{:?}", r.findings);
}

/// A virtual environment with the fixtures' packages, at their versions.
fn venv(root: &Path) -> PathBuf {
    let python = if cfg!(windows) { "python" } else { "python3" };
    let env = root.join(".venv");
    let ok = std::process::Command::new(python)
        .args(["-m", "venv"])
        .arg(&env)
        .status()
        .unwrap();
    assert!(ok.success());
    let bin = env.join(if cfg!(windows) { "Scripts" } else { "bin" });
    let out = std::process::Command::new(bin.join("python"))
        .args([
            "-m",
            "pip",
            "install",
            "-q",
            "Django==6.1.4",
            "fastapi==0.168.4",
            "pydantic-settings",
            "SQLAlchemy==2.1.10",
            "flask==3.1.3",
            "flask-sqlalchemy==3.1.1",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "pip: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    bin.join("python")
}

#[test]
#[ignore = "requires Python 3.12+, pip and PyPI"]
fn the_python_fixtures_pass_djangos_check_and_import() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(&root.join("site"), DJANGO);
    write(&root.join("api"), FASTAPI);
    write(&root.join("store"), FLASK);
    let python = venv(root);
    let run = |args: &[&str], cwd: &Path| {
        let out = std::process::Command::new(&python)
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?} in {}: {}{}",
            cwd.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    run(&["manage.py", "check"], &root.join("site"));
    // The URL patterns Django resolves are the ones the module lists.
    let urls = run(
        &[
            "-c",
            "import django, os; os.environ['DJANGO_SETTINGS_MODULE']='shop.settings'; django.setup(); \
             from django.urls import reverse; print(reverse('orders'), reverse('order', args=[7]))",
        ],
        &root.join("site"),
    );
    assert_eq!(urls.trim(), "/orders/ /orders/7/");
    let routes = run(
        &[
            "-c",
            "from app.main import app; print(sorted((m.upper(), p) for p, ops in app.openapi()['paths'].items() for m in ops))",
        ],
        &root.join("api"),
    );
    // As the module lists them: `GET /orders/{order_id}`, `POST /orders/`.
    assert_eq!(
        routes.trim(),
        "[('GET', '/orders/{order_id}'), ('POST', '/orders/')]"
    );
    run(&["-c", "import app.models"], &root.join("api"));
    let rules = run(
        &[
            "-c",
            "from web.app import app; print(sorted(str(r) for r in app.url_map.iter_rules() if r.endpoint != 'static'))",
        ],
        &root.join("store"),
    );
    assert_eq!(rules.trim(), "['/', '/catalog/<int:product_id>']");
}

#[test]
#[ignore = "requires Cargo and crates.io"]
fn the_axum_fixture_builds() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), AXUM);
    let out = std::process::Command::new(env!("CARGO"))
        .args(["build", "--quiet"])
        .current_dir(dir.path())
        .env("CARGO_TARGET_DIR", dir.path().join("target"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A folder that is both a Python and a JavaScript project (a uv and a
/// Bun workspace at one root): each project reports its own language's
/// frameworks, so Node is not listed twice.
#[test]
fn a_folder_of_two_languages_reports_each_projects_own_frameworks() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("both");
    write(
        &root,
        &[
            (
                "pyproject.toml",
                "[project]\nname = \"both\"\nversion = \"1.0\"\ndependencies = [\"fastapi==0.168.4\"]\n",
            ),
            (
                "main.py",
                "from fastapi import FastAPI\n\napp = FastAPI()\n\n@app.get(\"/\")\ndef root():\n    return {}\n",
            ),
            (
                "package.json",
                "{\"name\": \"both\", \"private\": true, \"dependencies\": {\"express\": \"^5.1.0\"}}\n",
            ),
        ],
    );
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch.native = false;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.request_projects().unwrap();
    wait(&mut ide, "discovery", |ide| {
        matches!(ide.projects(), ProjectsState::Ready(_))
    });
    let ProjectsState::Ready(found) = ide.projects().clone() else {
        unreachable!()
    };
    let mut seen = Vec::new();
    for project in &found.projects {
        ide.request_framework_facts(&project.id).unwrap();
        wait(&mut ide, "the framework scan", |ide| {
            ide.framework_report()
                .is_some_and(|r| r.state != ReportState::Running)
        });
        let r = ide.framework_report().unwrap();
        let names: Vec<String> = r.frameworks.iter().map(|f| f.name.to_owned()).collect();
        seen.push((project.language.as_str().to_owned(), names));
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            (
                "javascript".to_owned(),
                vec!["Node.js packages".to_owned(), "Express".to_owned()]
            ),
            ("python".to_owned(), vec!["FastAPI".to_owned()]),
        ]
    );
}
