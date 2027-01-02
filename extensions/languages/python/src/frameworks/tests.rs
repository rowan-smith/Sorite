use ide_language_api::frameworks::{
    FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_language_api::project_model::ProjectFacts;

use super::django::Django;
use super::fastapi::FastApi;
use super::flask::Flask;
use super::sqlalchemy::SqlAlchemy;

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

fn detect(
    module: &dyn FrameworkModule,
    file: &str,
    text: &str,
) -> Option<(Option<String>, String)> {
    let facts = ProjectFacts::default();
    let input = ProjectInput {
        file: Some((file, text)),
        target_frameworks: &[],
        facts: &facts,
    };
    module.detect(&input).map(|d| (d.version, d.evidence))
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn detection_reads_requirement_versions() {
    let pyproject = "[project]\nname = \"shop\"\ndependencies = [\"Django>=6.1,<7\", \"fastapi[standard]==0.168.4\", \"SQLModel\"]\n";
    assert_eq!(
        detect(&Django, "pyproject.toml", pyproject),
        Some((Some("6".into()), "django 6.1 in pyproject.toml".into()))
    );
    assert_eq!(
        detect(&FastApi, "pyproject.toml", pyproject).map(|d| d.0),
        Some(Some("0.168".into()))
    );
    assert_eq!(
        detect(&SqlAlchemy, "pyproject.toml", pyproject).map(|d| d.0),
        Some(Some("2".into()))
    );
    assert_eq!(detect(&Flask, "pyproject.toml", pyproject), None);
    assert_eq!(
        detect(&Flask, "requirements.txt", "flask==3.1.3\n").map(|d| d.0),
        Some(Some("3".into()))
    );
}

#[test]
fn django_urls_models_and_settings() {
    let urls = r#"from django.urls import include, path, re_path
from . import views

urlpatterns = [
    path("orders/", views.order_list, name="orders"),
    path("orders/<int:pk>/", views.OrderDetail.as_view(), name="order"),
    re_path(r"^legacy/(?P<id>\d+)$", views.legacy),
    path("api/", include("api.urls")),
]
"#;
    let f = facts(&Django, "shop/urls.py", urls);
    assert_eq!(
        rows(&f, FactKind::Endpoint),
        pairs(&[
            ("/orders/", "view order_list, name orders"),
            ("/orders/<int:pk>/", "view OrderDetail, name order"),
            ("regex ^legacy/(?P<id>\\d+)$", "view legacy"),
            ("/api/", "includes api.urls"),
        ])
    );
    let links: Vec<_> = f.iter().map(|f| f.link.clone()).collect();
    assert_eq!(
        links[0],
        Some(FactLink::Symbol {
            name: "order_list".into()
        })
    );
    assert_eq!(
        links[1],
        Some(FactLink::Type {
            name: "OrderDetail".into()
        })
    );
    assert_eq!(
        links[3],
        Some(FactLink::File {
            path: "api/urls.py".into()
        })
    );

    let models = r#"from django.db import models

class Stamped(models.Model):
    created = models.DateTimeField(auto_now_add=True)

    class Meta:
        abstract = True

class Customer(Stamped):
    name = models.CharField(max_length=100)

class Order(models.Model):
    customer = models.ForeignKey(Customer, on_delete=models.CASCADE, related_name="orders")
    parent = models.ForeignKey("self", null=True, on_delete=models.SET_NULL)
    tags = models.ManyToManyField("catalog.Tag")

    class Meta:
        db_table = "shop_orders"
"#;
    let f = facts(&Django, "orders/models.py", models);
    // `Customer` derives from an abstract model, not `models.Model`
    // directly: not recognised (said in the guide).
    assert_eq!(
        rows(&f, FactKind::Entity),
        pairs(&[
            ("Order", "table shop_orders"),
            ("Order.customer", "ForeignKey Customer, related name orders"),
            ("Order.parent", "ForeignKey Order"),
            ("Order.tags", "ManyToManyField Tag"),
        ])
    );

    let settings = r#"INSTALLED_APPS = ["django.contrib.admin", "orders", "catalog"]
ROOT_URLCONF = "shop.urls"
DATABASES = {"default": {"ENGINE": "django.db.backends.sqlite3", "NAME": "db.sqlite3"}}
"#;
    let f = facts(&Django, "shop/settings.py", settings);
    assert_eq!(
        rows(&f, FactKind::ConfigBinding),
        pairs(&[
            ("INSTALLED_APPS orders", "installed app"),
            ("INSTALLED_APPS catalog", "installed app"),
            ("ROOT_URLCONF", "shop.urls"),
            ("DATABASES ENGINE", "django.db.backends.sqlite3"),
        ])
    );
    let root = f.iter().find(|f| f.name == "ROOT_URLCONF").unwrap();
    assert_eq!(
        root.link,
        Some(FactLink::File {
            path: "shop/urls.py".into()
        })
    );
}

#[test]
fn flask_routes_blueprints_and_config() {
    let app = r#"from flask import Flask, Blueprint

app = Flask(__name__)
app.config["SECRET_KEY"] = "dev"
app.config.from_prefixed_env()
orders = Blueprint("orders", __name__, url_prefix="/orders")

@app.route("/")
def index():
    return "hi"

@orders.route("/<int:id>", methods=["GET", "POST"])
def order(id):
    return str(id)

@orders.delete("/<int:order_id>")
def remove(order_id):
    return ""

@app.get("/")
def again():
    return ""

app.register_blueprint(orders)
"#;
    let f = facts(&Flask, "shop/app.py", app);
    assert_eq!(
        rows(&f, FactKind::Endpoint),
        pairs(&[
            ("GET /", "view index on app"),
            ("GET, POST /orders/<int:id>", "view order on orders"),
            ("DELETE /orders/<int:order_id>", "view remove on orders"),
            ("GET /", "view again on app"),
            ("/", "mounts blueprint orders"),
        ])
    );
    assert_eq!(
        rows(&f, FactKind::ConfigBinding),
        pairs(&[
            ("SECRET_KEY", "set in code"),
            ("config.from_prefixed_env", "FLASK_"),
        ])
    );
    assert_eq!(
        rows(&f, FactKind::LaunchProfile),
        pairs(&[("flask --app shop.app run", "development server for app")])
    );
    let found = Flask.inspect(&f);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rule, "flask/duplicate-route");
    assert_eq!(found[0].facts, vec![1, 4]);
}

#[test]
fn fastapi_operations_dependencies_and_settings() {
    let main = r#"from typing import Annotated
from fastapi import APIRouter, Depends, FastAPI
from pydantic_settings import BaseSettings, SettingsConfigDict

class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_prefix="SHOP_")
    database_url: str = "sqlite://"
    debug: bool = False

app = FastAPI()
router = APIRouter(prefix="/orders", tags=["orders"])

def get_db():
    yield None

@router.get("/{order_id}", response_model=Order)
def read_order(order_id: int, db: Annotated[object, Depends(get_db)]):
    return None

@router.post("/")
async def create_order(db=Depends(get_db)):
    return None

app.include_router(router)
"#;
    let f = facts(&FastApi, "app/main.py", main);
    assert_eq!(
        rows(&f, FactKind::Endpoint),
        pairs(&[
            (
                "GET /orders/{order_id}",
                "handler read_order, response model Order"
            ),
            ("POST /orders/", "handler create_order"),
            ("/", "mounts router router"),
        ])
    );
    assert_eq!(
        rows(&f, FactKind::Injection),
        pairs(&[
            ("get_db", "Depends in read_order"),
            ("get_db", "Depends in create_order"),
        ])
    );
    assert_eq!(
        rows(&f, FactKind::ConfigBinding),
        pairs(&[
            (
                "SHOP_DATABASE_URL",
                "Settings.database_url from the environment"
            ),
            ("SHOP_DEBUG", "Settings.debug from the environment"),
        ])
    );
}

#[test]
fn sqlalchemy_models_relationships_and_keys() {
    let models = r#"from sqlalchemy import ForeignKey
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column, relationship
from sqlmodel import Field, SQLModel

class Base(DeclarativeBase):
    pass

class Order(Base):
    __tablename__ = "orders"
    id: Mapped[int] = mapped_column(primary_key=True)
    items: Mapped[list["OrderItem"]] = relationship(back_populates="order")

class OrderItem(Base):
    __tablename__ = "order_items"
    order_id: Mapped[int] = mapped_column(ForeignKey("orders.id"))
    order: Mapped["Order"] = relationship(back_populates="items")

class Hero(SQLModel, table=True):
    team_id: int | None = Field(default=None, foreign_key="team.id")

class HeroRead(SQLModel):
    name: str
"#;
    let f = facts(&SqlAlchemy, "app/models.py", models);
    assert_eq!(
        rows(&f, FactKind::Entity),
        pairs(&[
            ("Order", "table orders"),
            (
                "Order.items",
                "relationship OrderItem, back populates order"
            ),
            ("OrderItem", "table order_items"),
            ("OrderItem.order_id", "foreign key orders.id"),
            (
                "OrderItem.order",
                "relationship Order, back populates items"
            ),
            ("Hero", "table hero by convention"),
            ("Hero.team_id", "foreign key team.id"),
        ])
    );
    let item = f.iter().find(|f| f.name == "Order.items").unwrap();
    assert_eq!(
        item.link,
        Some(FactLink::Type {
            name: "OrderItem".into()
        })
    );
}

#[test]
fn applications_built_by_different_functions_never_conflict() {
    // Tests and application factories build their own applications.
    let flask = r#"from flask import Flask

def test_index():
    app = Flask(__name__)

    @app.route("/")
    def index():
        return ""

def test_other():
    app = Flask(__name__)

    @app.route("/")
    def other():
        return ""

    @app.get("/")
    def again():
        return ""
"#;
    let f = facts(&Flask, "tests/test_basic.py", flask);
    assert_eq!(f.iter().filter(|f| f.kind == FactKind::Endpoint).count(), 3);
    let found = Flask.inspect(&f);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].message.starts_with("2 handlers answer GET /:"));
    // A blueprint is mounted where it is registered, and a rule for
    // another subdomain is another route.
    let scoped = r#"from flask import Blueprint, Flask

app = Flask(__name__)
parent = Blueprint("parent", __name__)

@app.route("/")
def index():
    return ""

@app.route("/", subdomain="foo")
def foo():
    return ""

@parent.route("/")
def parent_index():
    return ""
"#;
    let f = facts(&Flask, "shop/app.py", scoped);
    assert_eq!(f.iter().filter(|f| f.kind == FactKind::Endpoint).count(), 3);
    assert!(Flask.inspect(&f).is_empty(), "{:?}", Flask.inspect(&f));
    let fastapi = r#"from fastapi import FastAPI

def make_a():
    app = FastAPI()

    @app.get("/items")
    def one():
        return []

def make_b():
    app = FastAPI()

    @app.get("/items")
    def two():
        return []
"#;
    let f = facts(&FastApi, "tests/test_apps.py", fastapi);
    assert_eq!(f.iter().filter(|f| f.kind == FactKind::Endpoint).count(), 2);
    assert!(FastApi.inspect(&f).is_empty());
}

#[test]
fn fastapi_follows_what_a_dependency_depends_on() {
    use ide_language_api::injection::Wiring;
    let main = r#"from fastapi import Depends, FastAPI, Security
app = FastAPI()
def get_db(): yield None
def get_user(db = Depends(get_db), token: str = Security(auth.scheme)): return None
@app.get("/me")
def me(user = Depends(get_user)): return user
"#;
    let found = facts(&FastApi, "main.py", main);
    let rows: Vec<(&str, &str)> = (found.iter())
        .filter_map(|f| match f.wiring.as_deref()? {
            Wiring::Asks(a) => Some((a.consumer.as_str(), a.service.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("me", "get_user"),
            ("get_user", "get_db"),
            ("get_user", "scheme")
        ]
    );
}
