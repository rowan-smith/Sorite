use ide_language_api::frameworks::{
    FactKind, FactLink, FileInput, FrameworkFact, FrameworkModule, ProjectInput,
};
use ide_language_api::project_model::ProjectFacts;

use super::jpa::Jpa;
use super::spring::{Spring, join_path, placeholders};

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

fn names(facts: &[FrameworkFact], kind: FactKind) -> Vec<(String, String)> {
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

const CONTROLLER: &str = r#"
package shop.web;

@RestController
@RequestMapping("/api/orders")
public class OrderController {
    private final OrderService orders;
    @Autowired private Clock clock;

    public OrderController(OrderService orders, @Value("${shop.page-size:20}") int pageSize) {
        this.orders = orders;
    }

    @GetMapping("/{id}")
    public Order get(@PathVariable long id) { return orders.find(id); }

    @PostMapping
    public Order create(@RequestBody Order order) { return order; }

    @RequestMapping(path = {"/a", "/b"}, method = {RequestMethod.PUT, RequestMethod.PATCH})
    void both() {}

    // @DeleteMapping("/x") in a comment is not a mapping
    private String note = "@GetMapping(\"/y\")";
}
"#;

#[test]
fn request_mappings_join_the_class_prefix_and_link_the_handler() {
    let found = facts(
        &Spring,
        "src/main/java/shop/web/OrderController.java",
        CONTROLLER,
    );
    let endpoints = names(&found, FactKind::Endpoint);
    assert_eq!(
        endpoints,
        [
            (
                "GET /api/orders/{id}".to_string(),
                "OrderController.get".to_string()
            ),
            ("POST /api/orders".into(), "OrderController.create".into()),
            ("PUT /api/orders/a".into(), "OrderController.both".into()),
            ("PATCH /api/orders/a".into(), "OrderController.both".into()),
            ("PUT /api/orders/b".into(), "OrderController.both".into()),
            ("PATCH /api/orders/b".into(), "OrderController.both".into()),
        ]
    );
    let get = found
        .iter()
        .find(|f| f.name == "GET /api/orders/{id}")
        .unwrap();
    assert!(matches!(&get.link, Some(FactLink::Here { name, line: 14, .. }) if name == "get"));
}

#[test]
fn beans_injection_points_and_properties_are_listed() {
    let found = facts(&Spring, "OrderController.java", CONTROLLER);
    assert_eq!(
        names(&found, FactKind::Service),
        [(
            "OrderController".to_string(),
            "@RestController bean".to_string()
        )]
    );
    assert_eq!(
        names(&found, FactKind::Injection),
        [
            (
                "Clock".to_string(),
                "field OrderController.clock".to_string()
            ),
            (
                "OrderService".into(),
                "constructor of OrderController, parameter orders".into()
            ),
        ]
    );
    assert_eq!(
        names(&found, FactKind::ConfigBinding),
        [(
            "shop.page-size".to_string(),
            "@Value in OrderController".to_string()
        )]
    );
    let config = r#"
@Configuration
public class ShopConfig {
    @Bean
    public Clock clock() { return Clock.systemUTC(); }
    @Bean("fastClock") Clock other() { return null; }
}
@Service
class JpaOrderService implements OrderService {
    JpaOrderService(OrderRepository repository) {}
    JpaOrderService() {}
}
@ConfigurationProperties(prefix = "shop")
record ShopProperties(String name, int pageSize) {}
"#;
    let found = facts(&Spring, "ShopConfig.java", config);
    assert_eq!(
        names(&found, FactKind::Service),
        [
            ("ShopConfig".to_string(), "@Configuration bean".to_string()),
            ("clock".into(), "@Bean Clock from ShopConfig.clock".into()),
            (
                "fastClock".into(),
                "@Bean Clock from ShopConfig.other".into()
            ),
            (
                "JpaOrderService".into(),
                "@Service bean, implements OrderService".into()
            ),
        ]
    );
    // Two constructors and neither marked: Spring's choice is not read.
    assert!(names(&found, FactKind::Injection).is_empty());
    assert_eq!(
        names(&found, FactKind::ConfigBinding),
        [("shop.*".to_string(), "bound to ShopProperties".to_string())]
    );
}

#[test]
fn duplicate_mappings_are_findings() {
    let src = r#"
@RestController
class A {
    @GetMapping("/orders/{id}") Order one() { return null; }
    @GetMapping("/orders/{orderId}/") Order two() { return null; }
    @PostMapping("/orders/{id}") Order three() { return null; }
}
"#;
    let found = facts(&Spring, "A.java", src);
    let findings = Spring.inspect(&found);
    assert_eq!(findings.len(), 1);
    // Fact 0 is the controller bean itself.
    assert_eq!(findings[0].facts, [1, 2]);
}

#[test]
fn entities_relationships_and_repositories_are_listed() {
    let src = r#"
@Entity
@Table(name = "orders")
public class Order {
    @Id @GeneratedValue Long id;
    @OneToMany(mappedBy = "order", cascade = CascadeType.ALL)
    private List<OrderItem> items = new ArrayList<>();
    @ManyToOne Customer customer;
}
@Entity class Customer { @Id Long id; }
public interface OrderRepository extends JpaRepository<Order, Long> {
    List<Order> findByCustomer(Customer c);
}
interface Unrelated extends Comparable<Order> {}
"#;
    let found = facts(&Jpa, "Order.java", src);
    assert_eq!(
        names(&found, FactKind::Entity),
        [
            ("Order".to_string(), "table orders".to_string()),
            (
                "Order.items".into(),
                "@OneToMany OrderItem, mapped by OrderItem.order".into()
            ),
            ("Order.customer".into(), "@ManyToOne Customer".into()),
            (
                "Customer".into(),
                "table Customer by convention (the provider's naming strategy may change it)"
                    .into()
            ),
        ]
    );
    let repos = names(&found, FactKind::DataContext);
    assert_eq!(
        repos,
        [(
            "OrderRepository".to_string(),
            "Spring Data JpaRepository of Order".to_string()
        )]
    );
    let repo = found
        .iter()
        .find(|f| f.kind == FactKind::DataContext)
        .unwrap();
    assert_eq!(
        repo.link,
        Some(FactLink::Type {
            name: "Order".into()
        })
    );
}

#[test]
fn detection_reads_maven_and_gradle_versions() {
    let pom = r#"<project>
  <parent>
    <groupId>org.springframework.boot</groupId>
    <artifactId>spring-boot-starter-parent</artifactId>
    <version>4.0.1</version>
  </parent>
  <dependencies>
    <dependency><groupId>org.springframework.boot</groupId><artifactId>spring-boot-starter-data-jpa</artifactId></dependency>
  </dependencies>
</project>"#;
    assert_eq!(
        detect(&Spring, "pom.xml", pom),
        Some((Some("4".into()), "spring-boot-starter-parent 4.0.1".into()))
    );
    assert_eq!(
        detect(&Jpa, "pom.xml", pom),
        Some((Some("3".into()), "spring-boot-starter-data-jpa".into()))
    );
    let gradle = "plugins {\n    id(\"org.springframework.boot\") version \"3.5.7\"\n}\ndependencies {\n    implementation(\"org.hibernate.orm:hibernate-core:7.1.0.Final\")\n}\n";
    assert_eq!(
        detect(&Spring, "build.gradle.kts", gradle),
        Some((Some("3".into()), "org.springframework.boot 3.5.7".into()))
    );
    assert_eq!(
        detect(&Jpa, "build.gradle.kts", gradle),
        Some((Some("3".into()), "hibernate-core 7.1.0.Final".into()))
    );
    assert_eq!(
        detect(
            &Spring,
            "pom.xml",
            "<project><artifactId>plain</artifactId></project>"
        ),
        None
    );
}

#[test]
fn paths_and_placeholders() {
    assert_eq!(join_path("/api/", "/x"), "/api/x");
    assert_eq!(join_path("api", ""), "/api");
    assert_eq!(join_path("", ""), "/");
    assert_eq!(placeholders("${a.b:1} and ${c}"), ["a.b", "c"]);
}

#[test]
fn beans_say_their_types_scope_name_and_condition() {
    use ide_language_api::injection::{Lifetime, Wiring};
    let src = r#"
@Service("orders") @Primary @Profile("prod")
class JpaOrders extends Base<Order> implements Orders, java.util.function.Supplier<Order> {
    @Autowired(required = false) Mailer mailer;
    @Resource(name = "fast") Cache cache;
    JpaOrders(List<Rule> rules, Optional<Clock> clock, ObjectProvider<Report> reports,
              @Qualifier("slow") Cache other, Map<String, Plugin> plugins, int size) {}
}
@Component @Scope(ConfigurableBeanFactory.SCOPE_PROTOTYPE) class URLReader {}
@Component @RequestScope class Basket {}
@Configuration
class Config {
    @Bean @ConditionalOnMissingBean Repo<Order> repo(DataSource source) { return null; }
}
"#;
    let found = facts(&Spring, "Shop.java", src);
    let mut provided = Vec::new();
    let mut asked = Vec::new();
    for f in &found {
        match f.wiring.as_deref() {
            Some(Wiring::Provides(p)) => provided.push(p.clone()),
            Some(Wiring::Asks(a)) => asked.push(format!(
                "{} {}:{}{}{}{}{}",
                a.consumer,
                a.name,
                a.service,
                a.key
                    .as_ref()
                    .map(|k| format!(" key {k}"))
                    .unwrap_or_default(),
                if a.many { " many" } else { "" },
                if a.optional { " optional" } else { "" },
                if a.later { " later" } else { "" },
            )),
            _ => {}
        }
    }
    let orders = &provided[0];
    assert_eq!(
        orders.services,
        ["JpaOrders", "Base<Order>", "Orders", "Supplier<Order>"]
    );
    assert_eq!(orders.key.as_deref(), Some("orders"));
    assert_eq!(orders.condition.as_deref(), Some("@Profile(\"prod\")"));
    assert!(orders.primary && !orders.only_if_none);
    let rest: Vec<(&str, Option<Lifetime>)> = (provided[1..].iter())
        .map(|p| (p.key.as_deref().unwrap_or(""), p.lifetime))
        .collect();
    assert_eq!(
        rest,
        [
            ("URLReader", Some(Lifetime::Each)),
            ("basket", Some(Lifetime::Scope)),
            ("config", Some(Lifetime::Application)),
            ("repo", Some(Lifetime::Application)),
        ]
    );
    let repo = &provided[4];
    assert_eq!(repo.services, ["Repo<Order>"]);
    assert!(repo.only_if_none);
    assert_eq!(
        asked,
        [
            "JpaOrders mailer:Mailer optional",
            "JpaOrders cache:Cache key fast",
            "JpaOrders rules:Rule many",
            "JpaOrders clock:Clock optional",
            "JpaOrders reports:Report later",
            "JpaOrders other:Cache key slow",
            "JpaOrders plugins:Plugin many",
            "Repo source:DataSource",
        ]
    );
}
