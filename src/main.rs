use std::fs::OpenOptions;
use std::io::{BufRead, Write};
use std::process;
use std::{env, io::BufReader};

use futures::{StreamExt, TryStreamExt, stream};

use crate::{
    error::{Error, Result},
    select::Selectable,
};

mod error;
mod select;

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();

    if args.is_empty() {
        println!("Failed to parse command line arguments");
        process::exit(1);
    }

    match rummage(&args[1..]).await {
        Err(Error::Web(err)) => {
            println!("Modrinth API request failed: {err}");
            process::exit(-10)
        }
        Err(Error::Json(err)) => {
            println!("Failed to parse modrinth API response body: {err}");
            process::exit(-11)
        }
        Err(Error::Argument(msg)) => {
            println!("{}", msg);
            process::exit(-1)
        }
        Err(Error::Io(err)) => {
            println!("Interaction with console failed: {err}");
            process::exit(-12)
        }
        Err(Error::Api(err)) => {
            println!("Detected error in the modrinth API: {err}");
            process::exit(-13)
        }
        Ok(_) => process::exit(0),
    }
}

impl select::Selectable for i32 {
    fn display_info(&self) -> String {
        self.to_string() + "\n\n" + "this is a number, by the way"
    }
}

async fn rummage(args: &[String]) -> Result<()> {
    if args.is_empty() {
        return Err(Error::Argument(String::from(
            "rummage requires an operation. Type 'rummage help' for help.",
        )));
    }

    let (operation, op_args) = (args[0].as_str(), &args[1..]);

    match operation {
        "add" => add(op_args).await,
        "fetch" => fetch(op_args).await,
        arg => Err(Error::Argument(format!(
            "unknown argument '{arg}', type 'rummage help' for supported arguments."
        ))),
    }
}

async fn add(args: &[String]) -> Result<()> {
    if args.len() != 1 {
        return Err(Error::Argument(String::from(
            "add takes a single argument, type 'rummage help' for valid usage",
        )));
    }
    let query = args[0].as_str();
    let search_res = search(query).await?;

    if search_res.hits.is_empty() {
        println!("No projects found for query \"{query}\"");
        return Ok(());
    }

    select::prompt(&search_res.hits)?
        .map(|proj| append_project("rummage.list", proj))
        .unwrap_or(Ok(()))
}

async fn fetch(args: &[String]) -> Result<()> {
    if args.len() != 1 {
        return Err(Error::Argument(String::from(
            "fetch takes a single argument, type 'rummage help' for valid usage",
        )));
    }

    let game_version = args[0].as_str();

    println!("Fetching project files for version {game_version}");

    let project_versions: Vec<_> = stream::iter(read_projects_from_file("rummage.list").await?)
        .map(async |project| -> Result<(String, Vec<Version>)> {
            let versions = fetch_project_versions(&project, game_version).await?;
            let project_title = fetch_project(&project).await?.title;
            if versions.is_empty() {
                println!("Project {project_title} does not support version {game_version}");
            }
            Ok((project_title, versions))
        })
        .buffered(8)
        .try_collect()
        .await?;
    if list_versions(&project_versions, game_version)?.is_none() {
        return Ok(());
    }
    for (project, versions) in project_versions.iter().filter(|(_, vs)| !vs.is_empty()) {
        println!("Choose version for {project}");
        let selected_version = select::prompt(versions)?;
        if selected_version.is_none() {
            return Ok(());
        }

        download_version(selected_version.unwrap()).await?;
    }
    Ok(())
}

fn list_versions(versions: &[(String, Vec<Version>)], game_version: &str) -> Result<Option<()>> {
    println!("{:\n<2}", "");
    println!(
        "╔════{:═<56}╗",
        format!(" Project support for {} ", game_version)
    );
    versions
        .iter()
        .map(|(p, vs)| (p, versions_by_type(vs)))
        .for_each(|(proj, versions)| {
            let version_state_ansi = match versions.max {
                Some(VersionType::Alpha) | Some(VersionType::Beta) => "\x1b[33m",
                Some(VersionType::Release) => "\x1b[32m",
                None => "\x1b[31m",
            };
            println!(
                "║{}{: >20}    \x1b[90;2m{: <36}\x1b[0m║",
                version_state_ansi,
                proj,
                if versions.max.is_none() {
                    String::from("No matching versions")
                } else {
                    format!(
                        "{} release, {} beta, {} alpha",
                        versions.release, versions.beta, versions.alpha
                    )
                }
            )
        });
    println!("╚{:═<60}╝", "");
    println!("{:\n<2}", "");

    print!("[C]ontinue or [a]bort?\n> ");
    std::io::stdout().flush()?;
    let mut buf = String::new();
    std::io::stdin().read_line(&mut buf)?;

    let buf = buf.trim();
    if buf == "a" {
        println!("Aborted.");
        return Ok(None);
    }

    Ok(Some(()))
}

fn versions_by_type(versions: &[Version]) -> VersionsByType {
    let mut res = VersionsByType {
        max: None,
        release: 0,
        beta: 0,
        alpha: 0,
    };
    for version in versions {
        match version.version_type {
            VersionType::Alpha => res.alpha += 1,
            VersionType::Beta => res.beta += 1,
            VersionType::Release => res.release += 1,
        }
        if res.max.is_none() || version.version_type > res.max.unwrap() {
            res.max = Some(version.version_type);
        }
    }
    res
}

async fn read_projects_from_file(path: &str) -> Result<Vec<String>> {
    let file = OpenOptions::new().read(true).open(path)?;
    Ok(BufReader::new(file)
        .lines()
        .map(|l| {
            l.unwrap_or_else(|err| {
                println!("{}", err);
                String::new()
            })
            .split("#")
            .next()
            .unwrap()
            .trim()
            .to_string()
        })
        .collect())
}

async fn fetch_project(project_id: &str) -> Result<Project> {
    let client = reqwest::Client::new();
    Ok(serde_json::from_str(
        &client
            .get(format!("https://api.modrinth.com/v2/project/{project_id}"))
            .send()
            .await?
            .text()
            .await?,
    )?)
}

async fn fetch_project_versions(project_id: &str, game_version: &str) -> Result<Vec<Version>> {
    let client = reqwest::Client::new();
    let response = client
        .get(format!(
            "https://api.modrinth.com/v2/project/{project_id}/version"
        ))
        .query(&[("game_versions", format!("[\"{game_version}\"]"))])
        .query(&[("limit", "10")])
        .query(&[("loaders", "[\"fabric\"]")])
        .send()
        .await?
        .text()
        .await?;

    Ok(serde_json::from_str(&response)?)
}

async fn download_version(version: &Version) -> Result<()> {
    let file: PrimaryVersionFile = version.try_into()?;
    let client = reqwest::Client::new();
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(file.name.as_str())?
        .write_all(
            client
                .get(file.file_url)
                .send()
                .await?
                .text()
                .await?
                .as_bytes(),
        )?;
    println!("{}", file.name);
    Ok(())
}

async fn search(query: &str) -> Result<SearchRes> {
    let client = reqwest::Client::new();
    let response = client
        .get("https://api.modrinth.com/v2/search")
        .query(&[("query", query)])
        .query(&[("limit", "10")])
        .send()
        .await?
        .text()
        .await?;

    Ok(serde_json::from_str(&response)?)
}

fn append_project(path: &str, project: &Project) -> Result<()> {
    let mut file = OpenOptions::new().append(true).create(true).open(path)?;

    writeln!(file, "{}    # {}", project.project_id, project.title)?;

    println!("Added project \"{}\" to {path}", project.title);

    Ok(())
}

#[derive(serde::Deserialize, Debug)]
struct SearchRes {
    pub hits: Vec<Project>,
}

#[derive(serde::Deserialize, Debug)]
struct Project {
    #[serde(alias = "id")]
    pub project_id: String,
    pub title: String,
    pub description: String,
    pub downloads: u32,
    #[serde(alias = "team")]
    pub author: String,
}

impl select::Selectable for Project {
    fn display_info(&self) -> String {
        format!(
            "\x1b[1m{:title_width$}\x1b[0m({}, {} downloads)\n\x1b[3;90m{}\x1b[0m",
            self.title,
            self.author,
            self.downloads,
            self.description,
            title_width = 50
        )
    }
}

#[derive(serde::Deserialize, Debug)]
struct PrimaryVersionFile {
    pub name: String,
    pub file_url: String,
}

#[derive(serde::Deserialize, Debug)]
struct Version {
    pub name: String,
    pub version_number: String,
    pub files: Vec<File>,
    pub version_type: VersionType,
}

impl Selectable for Version {
    fn display_info(&self) -> String {
        let version_fmt = match self.version_type {
            VersionType::Alpha | VersionType::Beta => "\x1b[33m",
            VersionType::Release => "\x1b[32m",
        };
        let version_str = match self.version_type {
            VersionType::Alpha => "alpha",
            VersionType::Beta => "beta",
            VersionType::Release => "release",
        };
        format!(
            "{} ({}{}\x1b[0m, semver {})",
            self.name, version_fmt, version_str, self.version_number
        )
    }
}

impl TryFrom<&Version> for PrimaryVersionFile {
    type Error = Error;
    fn try_from(value: &Version) -> Result<PrimaryVersionFile> {
        value
            .files
            .iter()
            .filter(|f| f.primary)
            .next()
            .map(|f| PrimaryVersionFile {
                name: f.filename.clone(),
                file_url: f.url.clone(),
            })
            .ok_or(Error::Api(format!(
                "Version {} has no associated files!",
                value.name
            )))
    }
}

#[derive(serde::Deserialize, Debug, Eq, PartialEq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum VersionType {
    Alpha,
    Beta,
    Release,
}

#[derive(serde::Deserialize, Debug)]
struct File {
    pub filename: String,
    pub url: String,
    pub primary: bool,
}

struct VersionsByType {
    max: Option<VersionType>,
    release: usize,
    beta: usize,
    alpha: usize,
}
