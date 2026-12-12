use super::*;
#[test]
fn modern_trait_signatures_and_defaults_match_legacy_methods() {
    let modern = parse(r#"trait View {
        view(value: Self): Option<Vec<String>>;
        label<T>(x:T): T where T:Scalar -> y = x, y.
        log() -> print("called").
    }"#).unwrap();
    let legacy = parse(r#"trait View {
        fn view(value: Self) -> Option<Vec<String>>;
        fn label<T>(x:T) -> T where T:Scalar { y = x; return y; }
        fn log() { print("called"); }
    }"#).unwrap();
    assert_eq!(modern.traits, legacy.traits);
}
#[test]
fn trait_level_where_and_supertrait_headers_keep_effective_self_requirements() {
    let p=parse("trait Service:app::Source<Item=u64> where Self:Info,Self::Item:Integer{fn read(v:Self)->Self::Item{return Service::take(v);}}trait Alias:Service{}").unwrap();
    assert_eq!(
        p.traits[0].supertraits,
        Some("app::Source<Item=u64>+Info".into())
    );
    assert_eq!(p.traits[0].where_clause[0].ty.name, "Self::Item");
    assert_eq!(p.traits[1].supertraits, Some("Service".into()));
    assert!(p.traits[1].methods.is_empty());
    for source in [
        "trait A:B+B{}",
        "trait A:B<Item=u64> where Self:B<Item=u64>{}",
        "trait A:B where Self::Item {}",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
}
#[test]
fn where_and_associated_equalities_keep_nested_types_and_predicates() {
    let p=parse("fn read<C:Source,U>(codec:C)->C::Item where C:Source<Item=Vec<U>>,U:Integer,C::Item:Show{ return Source::take(codec); }struct Packet<C> where C:Source<Item=String>{value:C::Item}enum Event<C> where C:Source<Item=String>{Value(C::Item)}actor Store<C> where C:Source<Item=String>{on Ping(){}}impl<C> Source for Box<C> where C:Source<Item=String>{type Item=String;fn take(codec:Self)->Self::Item{return \"x\";}}").unwrap();
    let Item::Function(f) = &p.items[0] else {
        panic!()
    };
    assert_eq!(
        f.type_bounds,
        [Some("Source<Item=Vec<U>>".into()), Some("Integer".into())]
    );
    assert_eq!(f.where_clause[0].ty.name, "C::Item");
    assert_eq!(f.where_clause[0].bound, "Show");
    assert_eq!(p.impls[0].type_bounds, [Some("Source<Item=String>".into())]);
    let b = bounds::parse("app::Source<Item=Result<Vec<u64>,String>,Error=[u64;2]>+Check").unwrap();
    assert_eq!(bounds::parse(&bounds::format(&b)).unwrap(), b);
}
#[test]
fn where_parser_rejects_duplicate_equalities_and_unsupported_method_contracts() {
    for s in [
        "fn bad<T:A<Item=u64,Item=String>>(v:T){}",
        "fn bad<T:A<Item=u64>>(v:T) where T:A<Item=u64>{}",
        "fn bad<T:A<u64>>(v:T){}",
        "actor A<T>{on Get() where T:Integer{}}",
        "impl<T> A for T{fn get(value:Self) where T:Integer{}}",
    ] {
        assert!(parse(s).is_err(), "{s}");
    }
}
#[test]
fn associated_types_and_multiple_constraints_keep_metadata() {
    let p=parse("trait Source{type Item:Scalar+app::Check;fn take(source:Self)->Self::Item;}impl<T:Integer+app::Check> Source for Box<T>{type Item=T;fn take(source:Self)->Self::Item{return source.value;}}fn take<T:Source+app::Check>(source:T)->T::Item{return Source::take(source);}").unwrap();
    assert_eq!(
        p.traits[0].associated_types,
        [AssociatedType {
            name: "Item".into(),
            bound: Some("Scalar+app::Check".into())
        }]
    );
    assert_eq!(p.impls[0].associated_types[0].ty.name, "T");
    assert_eq!(p.impls[0].type_bounds, [Some("Integer+app::Check".into())]);
    assert_eq!(
        p.traits[0].methods[0]
            .function
            .output
            .as_ref()
            .unwrap()
            .name,
        "Self::Item"
    );
    for source in [
        "trait A{type Item;type Item;}",
        "impl A for u64{type Item=u64;type Item=u64;}",
        "fn f<T:A+A>(value:T){}",
        "fn f<T:A+>(value:T){}",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
}
#[test]
fn trait_and_generic_impl_metadata_keep_defaults_and_qualified_bounds() {
    let p=parse("trait View{fn view(value:Self)->String;fn label(value:Self)->String{return View::view(value);}}impl<T:app::View> View for Box<T>{fn view(value:Self)->String{return \"x\";}}fn f<T:app::View>(value:T)->T{return value;}").unwrap();
    assert_eq!(p.traits.len(), 1);
    assert!(!p.traits[0].methods[0].has_default);
    assert!(p.traits[0].methods[1].has_default);
    assert_eq!(p.impls[0].type_bounds, [Some("app::View".into())]);
    let Item::Function(f) = &p.items[0] else {
        panic!()
    };
    assert_eq!(f.type_bounds, [Some("app::View".into())]);
}
#[test]
fn trait_metadata_rejects_duplicates_method_generics_and_private_heap_access() {
    for source in [
        "trait A{fn f(value:Self);fn f(value:Self);}",
        "trait A{}",
        "struct Heap<T>{value:T}",
        "fn f(value:u64){value.__cel_heap_bytes;}",
    ] {
        assert!(parse(source).is_err(), "{source}");
    }
    assert!(parse("trait A{fn f<T>(self:Self, value:T)->T;}").is_ok());
    assert!(parse("impl A for String{fn f<T>(self:Self, value:T)->T{value}}").is_ok());
}
