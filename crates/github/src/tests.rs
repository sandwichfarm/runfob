use super::*;
use runfob_core::{Job, Outcome};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use ureq::{
    Body,
    http::{Request, Response},
};

const NAME: &str = "runfob-88f42-1";
const REPO: &str = "/repos/acme/lab";
const ORG: &str = "/orgs/acme/actions/runner-groups/42";
const JOBS: &str = "/repos/acme/lab/actions/runs/600/attempts/2/jobs?per_page=100&page=1";
const TOKEN: &str = "fake_fixture_personal_access_token";
const INSTALL: &str = "/app/installations/999/access_tokens";

fn repo() -> Scope {
    Scope::Repository {
        owner: "acme".to_owned(),
        repo: "lab".to_owned(),
    }
}

fn org() -> Scope {
    Scope::Organization {
        org: "acme".to_owned(),
        group_id: 42,
    }
}

fn pat() -> Credential {
    Credential::Token {
        token: Secret::new(TOKEN),
    }
}

struct Reply {
    method: Method,
    path: String,
    result: Result<Response<Body>>,
    expected_data: Option<Value>,
    expected_token: Option<&'static str>,
}

impl Reply {
    fn new(method: Method, path: impl Into<String>, code: u16, body: Value) -> Self {
        let data = if code == 204 {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        Self {
            method,
            path: path.into(),
            result: Ok(Response::builder()
                .status(code)
                .body(Body::builder().data(data))
                .unwrap()),
            expected_data: None,
            expected_token: None,
        }
    }

    fn header(mut self, key: &'static str, value: &str) -> Self {
        self.result
            .as_mut()
            .unwrap()
            .headers_mut()
            .insert(key, value.parse().unwrap());
        self
    }

    fn auth(mut self, token: &'static str) -> Self {
        self.expected_token = Some(token);
        self
    }

    fn data(mut self, value: Value) -> Self {
        self.expected_data = Some(value);
        self
    }
}

#[derive(Clone)]
struct Fixture(Arc<Mutex<VecDeque<Reply>>>);

impl Fixture {
    fn new(replies: Vec<Reply>) -> Self {
        Self(Arc::new(Mutex::new(VecDeque::from(replies))))
    }

    fn finished(&self) {
        assert!(
            self.0.lock().unwrap().is_empty(),
            "expected requests were never sent"
        );
    }
}

impl Transport for Fixture {
    fn send(&self, req: Request<Vec<u8>>) -> Result<Response<Body>> {
        let reply = self
            .0
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected HTTP call");
        assert_eq!(req.method(), &reply.method);
        assert_eq!(
            req.uri().to_string(),
            format!("https://api.github.com{}", reply.path)
        );
        assert_eq!(req.headers()["Accept"], "application/vnd.github+json");
        assert_eq!(req.headers()["X-GitHub-Api-Version"], "2026-03-10");
        let auth = &req.headers()["Authorization"];
        assert!(auth.is_sensitive());
        if let Some(expected) = reply.expected_token {
            assert!(auth == format!("Bearer {expected}").as_str());
        }
        if let Some(data) = reply.expected_data {
            assert_eq!(req.headers()["Content-Type"], "application/json");
            assert_eq!(serde_json::from_slice::<Value>(req.body()).unwrap(), data);
        }
        if req.method() != Method::POST {
            assert!(req.body().is_empty());
        }
        reply.result
    }
}

fn setup(target: &Scope, credential: &Credential, replies: Vec<Reply>) -> (Client, Fixture) {
    let fixture = Fixture::new(replies);
    let mut client = Client::new(target, credential).unwrap();
    client.transport = Box::new(fixture.clone());
    (client, fixture)
}

fn get(path: impl Into<String>, data: Value) -> Reply {
    Reply::new(Method::GET, path, 200, data)
}

fn private() -> Value {
    json!({"private":true,"full_name":"acme/lab","visibility":"private"})
}

fn group(id: u64) -> Value {
    json!({"id":id,"name":"Build team","visibility":"selected","allows_public_repositories":false})
}

fn targets() -> Reply {
    get(
        format!("{ORG}/repositories?per_page=100&page=1"),
        json!({"total_count":1,"repositories":[private()]}),
    )
}

fn runner(online: bool, busy: bool) -> Value {
    json!({"id":17, "name": NAME,"status":if online {"online"} else {"offline"}, "busy":busy})
}

fn create(code: u16, data: Value) -> Reply {
    Reply::new(
        Method::POST,
        format!("{REPO}/actions/runners/generate-jitconfig"),
        code,
        data,
    )
}

fn registration() -> Value {
    json!({"runner":{"id":17,"name":NAME},"encoded_jit_config":"YWJjZA=="})
}

fn status(busy: bool) -> Reply {
    get(format!("{REPO}/actions/runners/17"), runner(true, busy))
}

fn labels() -> Vec<String> {
    vec![
        "self-hosted".to_owned(),
        "x64".to_owned(),
        "linux".to_owned(),
    ]
}

#[test]
fn repository_setup_register_observe_and_retire() {
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![
            get(REPO, private()).auth(TOKEN),
            get(
                format!("{REPO}/actions/runners?per_page=1"),
                json!({"total_count":0,"runners":[]}),
            ),
            get(REPO, private()),
            create(201, registration()).auth(TOKEN).data(
                json!({"name":NAME,"runner_group_id":1,"work_folder":"_work","labels":labels()}),
            ),
            status(true),
            status(false),
            Reply::new(
                Method::DELETE,
                format!("{REPO}/actions/runners/17"),
                204,
                Value::Null,
            ),
            Reply::new(
                Method::GET,
                format!("{REPO}/actions/runners/17"),
                404,
                Value::Null,
            ),
        ],
    );
    client.check_access().unwrap();
    let created = client.create(NAME, &labels()).unwrap();
    assert_eq!(created.id, 17);
    assert_eq!(created.name, NAME);
    assert_eq!(created.config.expose(), "YWJjZA==");
    assert!(!format!("{created:?}").contains("YWJjZA"));
    assert_eq!(
        client.status(17).unwrap(),
        Some(Runner {
            id: 17,
            name: NAME.to_owned(),
            online: true,
            busy: true
        })
    );
    client.remove_idle(17, NAME).unwrap();
    client.remove_idle(17, NAME).unwrap();
    fixture.finished();
}

#[test]
fn organization_registration_respects_selection_and_id() {
    let (mut client, fixture) = setup(
        &org(),
        &pat(),
        vec![
            get(ORG, group(42)),
            targets(),
            Reply::new(
                Method::POST,
                "/orgs/acme/actions/runners/generate-jitconfig",
                201,
                registration(),
            )
            .data(
                json!({"name":NAME,"runner_group_id":42,"work_folder":"_work","labels":labels()}),
            ),
        ],
    );
    assert_eq!(client.create(NAME, &labels()).unwrap().id, 17);
    fixture.finished();
}

#[test]
fn group_picker_removes_broad_groups_and_sanitizes_names() {
    let mut allowed = group(42);
    allowed["name"] = json!("Build\nteam\u{202e}");
    let mut broad = group(43);
    broad["visibility"] = json!("all");
    let mut public = group(44);
    public["allows_public_repositories"] = json!(true);
    let (mut client, fixture) = setup(
        &org(),
        &pat(),
        vec![get(
            "/orgs/acme/actions/runner-groups?per_page=100&page=1",
            json!({"total_count":3,"runner_groups":[allowed,broad,public]}),
        )],
    );
    assert_eq!(
        client.groups().unwrap(),
        vec![Group {
            id: 42,
            name: "Buildteam".to_owned()
        }]
    );
    assert!(matches!(
        list_groups("bad/org", &pat()),
        Err(Error::InvalidScope)
    ));
    fixture.finished();
}

#[test]
fn visibility_changes_block_new_registrations() {
    for unsafe_repo in [
        json!({"full_name":"acme/lab","private":false}),
        json!({"full_name":"acme/lab","private":true,"visibility":"internal"}),
        json!({"full_name":"elsewhere/lab","private":true}),
    ] {
        let (mut client, fixture) = setup(
            &repo(),
            &pat(),
            vec![get(REPO, private()), get(REPO, unsafe_repo)],
        );
        client.verify_target().unwrap();
        assert_eq!(
            client.create(NAME, &labels()).unwrap_err(),
            Error::UnsafeTarget
        );
        assert!(client.repos.is_empty());
        fixture.finished();
    }

    for policy in [
        group(100),
        json!({"id":42,"name":"public","visibility":"selected","allows_public_repositories":true}),
    ] {
        let (mut client, fixture) = setup(&org(), &pat(), vec![get(ORG, policy)]);
        assert_eq!(client.verify_target(), Err(Error::UnsafeTarget));
        fixture.finished();
    }

    for selected in [
        json!([]),
        json!([{"private":false,"full_name":"acme/unsafe"}]),
        json!([{"private":true,"full_name":"other/moved"}]),
        json!([{"private":true,"full_name":"acme/../other"}]),
        json!([{"private":true,"full_name":"acme"}]),
        json!([private(), {"private":true,"full_name":"ACME/LAB"}]),
    ] {
        let (mut client, fixture) = setup(
            &org(),
            &pat(),
            vec![
                get(ORG, group(42)),
                get(
                    format!("{ORG}/repositories?per_page=100&page=1"),
                    json!({"total_count":selected.as_array().unwrap().len(),"repositories":selected}),
                ),
            ],
        );
        assert_eq!(client.verify_target(), Err(Error::UnsafeTarget));
        fixture.finished();
    }
}

#[test]
fn verify_every_page_and_ignore_link_headers() {
    let selected: Vec<Value> = (0..100)
        .map(|i| json!({"private":true,"full_name":format!("acme/project-{i}")}))
        .collect();
    let (mut client, fixture) = setup(
        &org(),
        &pat(),
        vec![
            get(ORG, group(42)),
            get(
                format!("{ORG}/repositories?per_page=100&page=1"),
                json!({"total_count":101,"repositories":selected}),
            )
            .header("link", "<https://redirect.invalid/>; rel=next"),
            get(
                format!("{ORG}/repositories?per_page=100&page=2"),
                json!({"total_count":101,"repositories":[private()]}),
            ),
        ],
    );
    client.verify_target().unwrap();
    assert_eq!(client.repos.len(), 101);
    fixture.finished();
}

#[test]
fn inconsistent_pages_cannot_authorize() {
    for batch in [
        json!({"total_count":1,"repositories":[]}),
        json!({"total_count":0,"repositories":[private()]}),
        json!({"total_count":10001,"repositories":[private()]}),
    ] {
        let (mut client, fixture) = setup(
            &org(),
            &pat(),
            vec![
                get(ORG, group(42)),
                get(format!("{ORG}/repositories?per_page=100&page=1"), batch),
            ],
        );
        assert_eq!(client.verify_target(), Err(Error::Malformed));
        fixture.finished();
    }
}

#[test]
fn no_delete_on_bad_identity_busy_or_unknown_state() {
    let mut wrong = runner(true, false);
    wrong["id"] = json!(18);
    let mut bad = runner(true, false);
    bad["status"] = json!("unrecognized");
    let mut nameless = runner(true, false);
    nameless["name"] = json!("");
    let path = format!("{REPO}/actions/runners/17");
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![
            get(&path, wrong),
            status(true),
            status(false),
            get(&path, bad),
            get(&path, nameless),
            status(false),
            Reply::new(Method::DELETE, &path, 404, Value::Null),
        ],
    );
    assert_eq!(client.remove_idle(17, NAME), Err(Error::IdentityMismatch));
    assert_eq!(client.remove_idle(17, NAME), Err(Error::Busy));
    assert_eq!(
        client.remove_idle(17, "other"),
        Err(Error::IdentityMismatch)
    );
    assert_eq!(client.remove_idle(17, NAME), Err(Error::Malformed));
    assert_eq!(client.remove_idle(17, NAME), Err(Error::Malformed));
    assert_eq!(client.remove_idle(17, NAME), Ok(()));
    fixture.finished();
}

#[test]
fn registration_timeout_and_name_reconciliation() {
    let mut interrupted = create(201, registration());
    interrupted.result = Err(Error::Network);
    let path = format!("{REPO}/actions/runners?name={NAME}&per_page=100&page=1");
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![
            get(REPO, private()),
            interrupted,
            get(
                &path,
                json!({"total_count":1,"runners":[runner(false,false)]}),
            ),
            get(
                &path,
                json!({"total_count":2,"runners":[runner(false,false),runner(true,true)]}),
            ),
            get(&path, json!({"total_count":0,"runners":[]})),
        ],
    );
    let err = client.create(NAME, &labels()).unwrap_err();
    assert!(err.uncertain());
    assert!(!err.permanent());
    assert!(!client.find(NAME).unwrap().unwrap().online);
    assert_eq!(client.find(NAME), Err(Error::IdentityMismatch));
    assert_eq!(client.find(NAME), Ok(None));
    fixture.finished();
}

#[test]
fn malformed_registration_does_not_leak_or_retry() {
    assert!(!valid_config(""));
    assert!(valid_config(&"A".repeat(96 * 1024)));
    assert!(!valid_config(&"A".repeat(96 * 1024 + 4)));
    for (code, body) in [
        (201, json!({"encoded_jit_config":"sensitive"})),
        (
            201,
            json!({"runner":{"id":17,"name":"wrong"},"encoded_jit_config":"sensitive"}),
        ),
        (
            201,
            json!({"runner":{"id":17,"name":NAME},"encoded_jit_config":"bad\nsensitive"}),
        ),
        (
            201,
            json!({"runner":{"id":17,"name":NAME},"encoded_jit_config":"===="}),
        ),
        (409, json!({})),
        (502, json!({})),
        (200, registration()),
    ] {
        let (mut client, fixture) = setup(
            &repo(),
            &pat(),
            vec![get(REPO, private()), create(code, body)],
        );
        let err = client.create(NAME, &labels()).unwrap_err();
        assert_eq!(err, Error::Uncertain);
        assert!(!format!("{err:?} {err}").contains("sensitive"));
        fixture.finished();
    }
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![get(REPO, private()), create(422, json!({"message":TOKEN}))],
    );
    let err = client.create(NAME, &labels()).unwrap_err();
    assert_eq!(err, Error::Rejected(422));
    assert!(err.permanent());
    assert!(!err.uncertain());
    assert!(err.cooldown().is_none());
    assert!(!format!("{err:?} {err}").contains(TOKEN));
    fixture.finished();
}

fn hint() -> Job {
    Job {
        repo: "acme/lab".into(),
        run_id: 600,
        attempt: 2,
        name: "test".into(),
        workflow: "Checks".into(),
        git_ref: "main".into(),
        commit: "abcdef".into(),
        job_id: 0,
    }
}

fn job_data() -> Value {
    json!({"id":701,"run_id":600,"run_attempt":2,"runner_id":17,"runner_name":NAME,"name":"test (macOS, stable)",
        "workflow_name":"Checks\n","head_branch":"release","head_sha":"deadcafe","status":"completed","conclusion":"success",
        "started_at":"2026-03-15T12:00:00Z",
        "steps":[
             {"name":"Set up job","started_at":"2026-03-15T12:00:00Z","completed_at":"2026-03-15T12:00:02Z","conclusion":"success"},
             {"name":"Build","started_at":"2026-03-15T13:00:02+01:00","completed_at":"2026-03-15T13:01:04+01:00","conclusion":"failure"},
             {"name":"Tests","started_at":null,"completed_at":null,"conclusion":"skipped"},
             {"name":"Deploy","started_at":"2026-03-15T11:59:59Z","completed_at":null,"conclusion":"cancelled"},
             {"name":"Diagnostic\u{1b}","started_at":"not-a-time","conclusion":null}
        ]
    })
}

fn jobs(list: Vec<Value>) -> Reply {
    get(JOBS, json!({"total_count":list.len(),"jobs":list}))
}

#[test]
fn job_history_pairs_one_matrix_execution_with_its_attempt_and_runner() {
    let mut other = job_data();
    other["runner_id"] = json!(12);
    let mut unmatched = job_data();
    unmatched["runner_name"] = json!("another-host");
    let (mut client, fixture) = setup(
        &org(),
        &pat(),
        vec![
            get(ORG, group(42)),
            targets(),
            jobs(vec![other, unmatched, job_data()]),
            jobs(vec![]),
        ],
    );
    let result = client.job(&hint(), 17, NAME).unwrap().unwrap();
    assert!(result.completed);
    assert_eq!(result.outcome, Outcome::Passed);
    assert_eq!(result.job.job_id, 701);
    assert_eq!(result.job.attempt, 2);
    assert_eq!(result.job.workflow, "Checks");
    assert_eq!(result.job.git_ref, "release");
    assert_eq!(result.job.commit, "deadcafe");
    assert_eq!(result.steps[0].duration_secs, 2);
    assert_eq!(result.steps[1].start_secs, 2);
    assert_eq!(result.steps[1].duration_secs, 62);
    assert_eq!(result.steps[1].outcome, Outcome::Failed);
    assert_eq!(result.steps[2].outcome, Outcome::Skipped);
    assert_eq!(result.steps[3].outcome, Outcome::Canceled);
    assert_eq!(result.steps[3].start_secs, 0);
    assert_eq!(result.steps[4].outcome, Outcome::Unknown);
    assert_eq!(result.steps[4].name, "Diagnostic");
    assert!(client.job(&hint(), 17, NAME).unwrap().is_none());
    fixture.finished();
}

#[test]
fn ambiguous_jobs_and_wrong_attempts_do_not_overwrite_history() {
    let mut wrong = job_data();
    wrong["run_attempt"] = json!(3);
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![
            get(REPO, private()),
            jobs(vec![wrong]),
            jobs(vec![job_data(), job_data()]),
            jobs(vec![job_data()]),
        ],
    );
    for job in [
        hint(),
        hint(),
        Job {
            job_id: 702,
            ..hint()
        },
    ] {
        assert!(matches!(
            client.job(&job, 17, NAME),
            Err(Error::IdentityMismatch)
        ));
    }
    fixture.finished();
}

#[test]
fn sparse_jobs_and_missing_permissions_leave_local_history_available() {
    let pending = json!({"id":701,"run_id":600,"runner_id":17,"runner_name":NAME,"name":"pending","status":"in_progress","conclusion":"success"});
    let (mut client, fixture) = setup(
        &repo(),
        &pat(),
        vec![
            get(REPO, private()),
            jobs(vec![pending]),
            Reply::new(Method::GET, JOBS, 403, Value::Null),
            Reply::new(Method::GET, JOBS, 404, Value::Null),
            Reply::new(Method::GET, JOBS, 429, Value::Null),
        ],
    );
    let result = client.job(&hint(), 17, NAME).unwrap().unwrap();
    assert!(!result.completed);
    assert!(result.steps.is_empty());
    assert_eq!(result.outcome, Outcome::Unknown);
    assert_eq!(result.job.workflow, "Checks");
    for _ in 0..2 {
        assert!(client.job(&hint(), 17, NAME).unwrap().is_none());
    }
    assert!(matches!(
        client.job(&hint(), 17, NAME),
        Err(Error::RateLimited(_))
    ));
    fixture.finished();
}

#[test]
fn untrusted_values_never_choose_the_api_target() {
    let (mut client, fixture) = setup(&repo(), &pat(), vec![get(REPO, private())]);
    for path in [
        "https://evil.invalid",
        "../repo",
        "acme/lab?foo",
        "acme/lab/extra",
        "bad",
    ] {
        let job = Job {
            repo: path.into(),
            ..hint()
        };
        assert!(matches!(
            client.job(&job, 17, NAME),
            Err(Error::InvalidInput)
        ));
    }
    let job = Job {
        repo: "acme/another".into(),
        ..hint()
    };
    assert!(matches!(
        client.job(&job, 17, NAME),
        Err(Error::InvalidScope)
    ));
    assert!(matches!(
        client.job(&hint(), 0, NAME),
        Err(Error::InvalidInput)
    ));
    assert!(matches!(
        client.create("../", &labels()),
        Err(Error::InvalidInput)
    ));
    assert!(matches!(client.create(NAME, &[]), Err(Error::InvalidInput)));
    assert!(matches!(
        client.create(NAME, &["\n".into()]),
        Err(Error::InvalidInput)
    ));
    assert_eq!(client.find("foo&name=unrelated"), Err(Error::InvalidInput));
    assert_eq!(client.status(0), Err(Error::InvalidInput));
    assert!(matches!(
        Client::new(
            &repo(),
            &Credential::Token {
                token: Secret::new("")
            }
        ),
        Err(Error::InvalidCredential)
    ));
    for path in ["@example.invalid", "//example.invalid", "/bad path"] {
        let result: Result<Value> =
            http::request(&fixture, Method::GET, path, &Secret::new(TOKEN), None);
        assert_eq!(result, Err(Error::InvalidInput));
    }
    let result: Result<Value> = http::request(
        &fixture,
        Method::GET,
        "/ok",
        &Secret::new("x\r\nsecret"),
        None,
    );
    assert_eq!(result, Err(Error::InvalidCredential));
    fixture.finished();
}

#[test]
fn rate_limits_are_distinct_from_expired_and_insufficient_credentials() {
    let cases = [
        (
            Reply::new(Method::GET, REPO, 401, Value::Null),
            Error::Authentication,
        ),
        (
            Reply::new(Method::GET, REPO, 403, json!({"message":"forbidden"})),
            Error::Forbidden,
        ),
        (
            Reply::new(
                Method::GET,
                REPO,
                403,
                json!({"message":"secondary rate limit exceeded"}),
            ),
            Error::RateLimited(Duration::from_secs(60)),
        ),
        (
            Reply::new(Method::GET, REPO, 403, Value::Null)
                .header("x-ratelimit-remaining", "0")
                .header("x-ratelimit-reset", "0"),
            Error::RateLimited(Duration::from_secs(1)),
        ),
        (
            Reply::new(Method::GET, REPO, 429, Value::Null).header("retry-after", "22"),
            Error::RateLimited(Duration::from_secs(22)),
        ),
        (
            Reply::new(Method::GET, REPO, 503, Value::Null),
            Error::Server(503),
        ),
        (
            Reply::new(Method::GET, REPO, 307, Value::Null)
                .header("location", "https://elsewhere.invalid/"),
            Error::Rejected(307),
        ),
    ];
    for (reply, expected) in cases {
        let (mut client, fixture) = setup(&repo(), &pat(), vec![reply]);
        let error = client.verify_target().unwrap_err();
        assert_eq!(error, expected);
        if let Error::RateLimited(delay) = expected {
            assert_eq!(error.cooldown(), Some(delay));
        }
        fixture.finished();
    }
}

#[test]
fn enforce_transport_bounds() {
    let agent = http::agent();
    assert_eq!(agent.config().max_redirects(), 0);
    assert!(agent.config().https_only());
    assert!(agent.config().proxy().is_none());
    let req = Request::get("http://127.0.0.1:0/")
        .body(Vec::new())
        .unwrap();
    assert!(matches!(agent.send(req), Err(Error::Network)));
    let mut reply = get(REPO, private());
    *reply.result.as_mut().unwrap().body_mut() =
        Body::builder().data(vec![0u8; 8 * 1024 * 1024 + 1]);
    let (mut client, fixture) = setup(&repo(), &pat(), vec![reply]);
    assert_eq!(client.verify_target(), Err(Error::Network));
    fixture.finished();
}

fn private_key() -> &'static rsa::PrivateKey {
    use rsa::Generate;
    static KEY: std::sync::OnceLock<rsa::PrivateKey> = std::sync::OnceLock::new();
    KEY.get_or_init(rsa::PrivateKey::generate)
}

fn app() -> Credential {
    use rsa::{pkcs1::EncodeRsaPrivateKey, pkcs8::LineEnding};
    let pem = private_key().to_pkcs1_pem(LineEnding::LF).unwrap();
    Credential::App {
        client_id: "Iv1.testclient".into(),
        installation_id: 999,
        private_key: Secret::new(pem.as_str()),
    }
}

fn mint(token: &'static str, grant: Value) -> Reply {
    Reply::new(
        Method::POST,
        INSTALL,
        201,
        json!({"token":token,"expires_at":"2099-01-01T00:00:00Z"}),
    )
    .data(grant)
}

#[test]
fn app_tokens_are_scoped_cached_and_never_used_for_the_other_purpose() {
    let manager = json!({"repositories":["lab"],"permissions":{"administration":"write"}});
    let reader = json!({"repositories":["lab"],"permissions":{"actions":"read"}});
    let (mut client, fixture) = setup(
        &repo(),
        &app(),
        vec![
            mint("manager", manager),
            get(REPO, private()).auth("manager"),
            status(false).auth("manager"),
            mint("reader", reader),
            jobs(vec![job_data()]).auth("reader"),
            jobs(vec![]).auth("reader"),
            status(true).auth("manager"),
        ],
    );
    client.verify_target().unwrap();
    assert!(!client.status(17).unwrap().unwrap().busy);
    assert!(client.job(&hint(), 17, NAME).unwrap().is_some());
    assert!(client.job(&hint(), 17, NAME).unwrap().is_none());
    assert!(client.status(17).unwrap().unwrap().busy);
    fixture.finished();
}

#[test]
fn app_group_management_does_not_depend_on_actions_access() {
    let (mut client, fixture) = setup(
        &org(),
        &app(),
        vec![
            mint(
                "manager",
                json!({"permissions":{"organization_self_hosted_runners":"write"}}),
            ),
            get(ORG, group(42)).auth("manager"),
            targets().auth("manager"),
            Reply::new(Method::POST, INSTALL, 422, Value::Null),
        ],
    );
    client.verify_target().unwrap();
    assert!(client.job(&hint(), 17, NAME).unwrap().is_none());
    fixture.finished();
}

#[test]
fn management_access_renews_a_minute_before_expiration() {
    let manager = json!({"repositories":["lab"],"permissions":{"administration":"write"}});
    let fixture = Fixture::new(vec![
        mint("first", manager.clone()),
        Reply::new(
            Method::POST,
            INSTALL,
            201,
            json!({"token":"second","expires_at":"2099-01-01T01:00:00Z"}),
        )
        .data(manager),
    ]);
    let mut auth = Auth::new(&app());
    let start = http::timestamp("2098-12-31T23:58:00Z").unwrap();
    for (offset, expected) in [(0, "first"), (59, "first"), (60, "second")] {
        let token = auth
            .token_at(&fixture, &repo(), None, start + offset)
            .unwrap();
        assert!(token.expose() == expected);
    }
    fixture.finished();
}

#[test]
fn revoked_installation_does_not_count_as_runner_removal() {
    let (mut client, fixture) = setup(
        &repo(),
        &app(),
        vec![Reply::new(Method::POST, INSTALL, 404, Value::Null)],
    );
    assert_eq!(client.remove_idle(17, NAME), Err(Error::Authentication));
    fixture.finished();
}

#[test]
fn expired_or_incomplete_token_is_never_sent() {
    for expires in ["bad-date", "2000-01-01T00:00:00Z"] {
        let (mut client, fixture) = setup(
            &repo(),
            &app(),
            vec![Reply::new(
                Method::POST,
                INSTALL,
                201,
                json!({"token":"rejected","expires_at":expires}),
            )],
        );
        assert_eq!(client.verify_target(), Err(Error::Malformed));
        fixture.finished();
    }
}

#[test]
fn installation_discovery_and_jwt_claims_for_both_pem_formats() {
    use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode};
    use rsa::pkcs8::{EncodePrivateKey, EncodePublicKey, LineEnding};
    let key = private_key();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let key8 = Secret::new(pem.as_str());
    let Credential::App {
        private_key: key1, ..
    } = app()
    else {
        unreachable!()
    };
    let public = key
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .unwrap();
    let verifier = DecodingKey::from_rsa_pem(public.as_bytes()).unwrap();
    let now = http::now();
    for secret in [&key1, &key8] {
        let jwt = auth::app_jwt("Iv1.testclient", secret, now).unwrap();
        let claims = decode::<Value>(jwt.expose(), &verifier, &Validation::new(Algorithm::RS256))
            .unwrap()
            .claims;
        assert_eq!(
            claims,
            json!({"iss":"Iv1.testclient","iat":now-60,"exp":now+540})
        );
    }
    let fixture = Fixture::new(vec![
        get("/orgs/acme/installation", json!({"id":999})),
        get("/repos/acme/lab/installation", json!({"id":0})),
    ]);
    assert_eq!(
        auth::discover(&fixture, &org(), "Iv1.testclient", &key1),
        Ok(999)
    );
    assert_eq!(
        auth::discover(&fixture, &repo(), "Iv1.testclient", &key8),
        Err(Error::Malformed)
    );
    assert_eq!(
        discover_installation(&repo(), "Iv1.testclient", &Secret::new("not a real key")),
        Err(Error::InvalidCredential)
    );
    assert!(matches!(auth::app_jwt("app", &key1, 0), Err(Error::Clock)));
    assert!(matches!(
        auth::app_jwt("app", &Secret::new("x".repeat(32_769)), now),
        Err(Error::InvalidCredential)
    ));
    assert_eq!(
        auth::discover(&fixture, &repo(), "invalid client id", &key1),
        Err(Error::InvalidCredential),
    );
    fixture.finished();
}

#[test]
fn non_text_rate_limit_header_uses_conservative_retry() {
    let mut reply = Reply::new(Method::GET, REPO, 429, Value::Null);
    reply.result.as_mut().unwrap().headers_mut().insert(
        "retry-after",
        ureq::http::HeaderValue::from_bytes(&[0x80]).unwrap(),
    );
    let (mut client, fixture) = setup(&repo(), &pat(), vec![reply]);
    assert_eq!(
        client.verify_target(),
        Err(Error::RateLimited(Duration::from_secs(60)))
    );
    fixture.finished();
}
