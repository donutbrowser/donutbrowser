//! Words of a name that never say what a profile is for: first names, and the
//! parts of a mail address or a domain.

use std::collections::HashSet;
use std::sync::LazyLock;

use super::words::fold;

/// The most common first names in our languages. One of them alone is never a
/// group.
const FIRST_NAMES: &str = "aaron abby abdul abel abigail ada adam adele adrian adriana agata agnes ahmed ahmet aida aisha alan alba albert alberto alejandra alejandro alena \
  alex alexa alexander alexandra alexandre alexei alexey alexis alfred ali alice alicia alina alisa alison allison alma alvaro amanda amber amelia amelie amina amir amy ana anastasia \
  anders andre andrea andreas andrei andres andrew andrey andy angel angela angelica angelina anita anja ann anna annabelle anne annette annie anthony anton antonia antonio anya \
  ariana ariel arjun arthur artem arturo ashley astrid audrey aurora austin ava axel ayse barbara bastian beatrice beatriz becky bella ben benjamin bernard bernd bernhard beth betty bianca \
  bill billy birgit bob bogdan boris brad bradley brandon brenda brian brianna bruce bruno bryan caleb cameron camila camille carina carl carla carlos carmen carol carolina caroline \
  carolyn casey caspar cassandra catherine cecilia celia celine cesar chad charles charlie charlotte chelsea cheryl chiara chloe chris christa christian christina christine christoph \
  christopher cindy claire clara clarissa claudia claudio clement clemens colin connor constantin cora corinna craig cristian cristina curtis cynthia dagmar daisy damian damien dan dana \
  daniel daniela daniele danielle danny dario darius darya dasha david dean deborah denis denise dennis derek diana diane diego dieter dietmar dima dirk dmitri dmitry dominic dominik \
  dominique donald donna dora doris dorothea dorothy doug douglas duc dustin dylan eddie edgar edith edouard eduard eduardo edward edwin egor eileen ekaterina elaine elena eleanor elias \
  elif elijah elisa elisabeth elise eliza elizabeth ella ellen elliot eloise elsa emil emilia emilie emily emine emma emmanuel enrico enrique enzo eric erica erich erik erika erin ernst \
  ethan eugen eugene eva evan evelyn evgeny fabian fabio fabrice fatima fatma federico felicia felipe felix ferdinand fernanda fernando filip fiona florence florian frances francesca \
  francesco francisco franck frank franz fred frederic frederik frieda friedrich gabriel gabriela gabriele gary gavin genevieve george georgia gerald gerard gerd gerhard gina giorgio \
  giovanni gisela giulia giuseppe gloria gonzalo gordon grace graham greg gregor gregory greta guido guillaume guillermo gustav gustavo hakan hanna hannah hans harald harold harry hassan \
  hasan hazel heather hector heidi heike heinrich helen helena helga helmut henri henrik henry herbert hermann hilda holger holly hugh hugo hung huseyin ian ibrahim ida ignacio igor ilona \
  ilya imran ines inga ingo ingrid irene irina iris isaac isabel isabella isabelle ivan ivana jack jackie jackson jacob jacqueline jacques jaime jake jakob jakub james jamie jan jana jane \
  janet janice janine jared jasmin jasmine jason javier jay jean jeanne jeff jeffrey jelena jennifer jenny jens jeremy jerome jerry jessica jesus jill jim jimmy joan joana joanna joao \
  joaquin jochen joe joel johan johann johanna johannes john johnny jon jonas jonathan jordan jorg jorge jose josef joseph josephine josh joshua joyce juan juana judith judy julia julian \
  juliana julie julien juliette julio jurgen justin justine kai karen karim karin karina karl karla karolina kate katerina katharina katherine kathleen kathrin kathryn kathy katie katja \
  katrin kay keith kelly kemal ken kenneth kerstin kevin khalid kim kimberly kirill klara klaus konrad konstantin kristen kristian kristin kristina kurt kyle lara larissa larry lars \
  laura lauren laurence laurent lea leah lee leila lena leo leon leonard leonardo leonie leonid leticia lewis liam lilian liliana lilly lily linda linh lisa logan lola lorenz lorenzo \
  lothar lou louis louisa louise luca lucas lucia luciana lucie lucy ludwig luis luisa lukas luke luna lydia lynn madeleine madison magda magdalena maksim malte mandy manfred manon manuel \
  manuela mara marc marcel marcela marcelo marcin marco marcos marcus margaret margarita margot maria mariana marianne marie marina mario marion marius mark marko marlene marta martha \
  martin martina marvin mary mason mateo matheus mathias mathieu mathilde matt matteo matthew matthias maurice max maxim maximilian maya megan mehmet mehmed melanie melissa mercedes merve \
  mia michael michal michel michele michelle miguel mihai mikael mike mikhail mila milan milena minh miriam mirko misha mohamed mohammed molly monica monika monique moritz murat mustafa \
  nadia nadine nadja naomi natalia natalie natasha nathalie nathan neil nelly nelson nguyen niamh nick nicola nicolas nicole niels nikita nikolai nikolas nils nina noah noel noemi nora \
  norbert norma norman octavio odile oksana olaf oleg olga oliver olivia olivier omar oscar osman otto owen pablo pamela paola paolo pascal patricia patrick patrik paul paula paulina pauline \
  paulo pavel pedro penelope peter petra petr philip philipp philippe phillip phuong pierre pietro piotr priya rachel rafael ralf ralph ramon ramona randy raphael raul ray raymond rebecca \
  regina reinhard remi renate rene ricardo riccardo richard rick rita rob robert roberto robin rodrigo roger roland rolf roman romain ron ronald rosa rosalie rose ross roxana ruben rudolf \
  ruslan russell ruth ryan sabine sabrina said salma salvador sam samantha samir samuel sandra sandro sandy sara sarah sascha sasha scott sean sebastian selin selma serena serge sergei \
  sergey sergio seth shane shannon sharon shirley sigrid silke silvia simon simona simone sofia sofie sonia sonja sophia sophie stefan stefanie stefano stella stephan stephanie stephen steve \
  steven stuart sue susan susana susanne suzanne sven svetlana sylvia sylvie tamara tania tanja tanya tara tatiana ted teresa terry thea theo theodor theresa thierry thomas thorsten tiago \
  tim timo timothy tina tobias todd tom tomas tommy toni tony torsten tracy trang travis tristan tuan tyler udo ulrich ulrike umut ursula ute uwe valentin valentina valentine valeria \
  valerie vanessa vasily vera veronica veronika veronique vicky victor victoria viktor viktoria vincent viola violeta virginia vivian vlad vladimir volker walter wanda wendy werner wilhelm \
  will william willy wojciech wolfgang xavier yana yann yannick yasmin yasmina yolanda yulia yuri yusuf yves yvette yvonne zachary zeynep zoe \
  анна мария елена ольга наталья татьяна ирина екатерина светлана юлия анастасия дарья марина ксения алина виктория полина софия вера надежда любовь галина людмила валентина лена оля наташа таня катя света юля \
  настя даша ира маша саша александр сергей дмитрий андрей алексей максим евгений иван михаил николай владимир артем игорь олег павел роман денис антон кирилл никита илья егор виктор юрий вадим руслан \
  тимур костя дима леша миша коля вова паша женя рома иванов петров смирнов кузнецов попов \
  太郎 花子 健一 翔太 大輔 美咲 陽菜 さくら ゆい はると みお ゆうた あおい 田中 佐藤 鈴木 高橋 山田 伊藤 渡辺 中村 小林 加藤 \
  李伟 王芳 张敏 刘洋 王伟 李娜 李强 张伟 小明 小红 小李 小王 小张 민준 서연 지훈 수진 민수 영희 철수";

/// Parts of an address, and mail providers. None is what a group is about.
const ADDRESS: &str = "com net org www http https html php info biz gmail googlemail hotmail outlook icloud protonmail \
  gmx aol rambler libero ymail mailbox";

/// Ends of a domain, which count only behind a dot.
const ENDS: &str = "io co me tv app dev shop store online site xyz cc ai to us uk de fr es it nl pl ru ua br mx jp cn kr \
  tr vn in eu ch at be se no dk fi pt cz ro hu gr ltd link pro club live gg so ly";

fn set(list: &str) -> HashSet<String> {
  list.split_whitespace().map(fold).collect()
}

pub fn is_first_name(folded: &str) -> bool {
  static NAMES: LazyLock<HashSet<String>> = LazyLock::new(|| set(FIRST_NAMES));
  NAMES.contains(folded)
}

pub fn is_address_part(folded: &str) -> bool {
  static PARTS: LazyLock<HashSet<String>> = LazyLock::new(|| set(ADDRESS));
  PARTS.contains(folded)
}

pub fn is_domain_end(folded: &str) -> bool {
  static PARTS: LazyLock<HashSet<String>> = LazyLock::new(|| set(ENDS));
  PARTS.contains(folded)
}

/// Where a mail address stands in a text: its start, its "@" and its end.
pub fn address(text: &str) -> Option<(usize, usize, usize)> {
  let at = text.find('@')?;
  let inside = |sign: char| sign.is_alphanumeric() || matches!(sign, '.' | '_' | '%' | '+' | '-');
  let start = text[..at]
    .char_indices()
    .rev()
    .take_while(|(_, sign)| inside(*sign))
    .last()
    .map(|(place, _)| place)?;
  let behind = &text[at + 1..];
  let end = behind
    .find(|sign: char| !(sign.is_alphanumeric() || matches!(sign, '.' | '-')))
    .unwrap_or(behind.len());
  let domain = behind[..end].trim_end_matches('.');
  domain
    .contains('.')
    .then_some((start, at, at + 1 + domain.len()))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_address_is_found_in_a_name() {
    assert_eq!(
      address("login-kestrel88@example.com (2)"),
      Some((0, 15, 27))
    );
    assert_eq!(address("box bo.wick@example.org"), Some((4, 11, 23)));
    assert_eq!(address("@handle"), None);
    assert_eq!(address("me@home"), None);
  }
}
